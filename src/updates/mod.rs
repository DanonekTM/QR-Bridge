//! Manual, fail-closed update check against signed release metadata.
//!
//! Trust model: QR-Bridge embeds Ed25519 public keys. A release publishes
//! `qr-bridge-manifest.json` plus a detached signature `qr-bridge-manifest.json.sig`
//! (hex). Every check must pass or the result is an error with no release link.
//! The release link shown to users is built from the compiled-in repository and the
//! *verified* version, never copied from the manifest.

pub mod fetch;
mod manifest;
pub use fetch::{HttpResponse, NetError, Transport, UreqTransport, fetch_signed_manifest};
pub use manifest::{Artifact, KeyTransition, MANIFEST_SCHEMA, Manifest, transition_message};

use std::time::{Duration, SystemTime};

use ed25519_dalek::{Signature, VerifyingKey};

/// Public GitHub repository ("owner/name") releases are checked against.
/// Override at build time with `QR_BRIDGE_UPDATE_REPO`.
pub const UPDATE_REPO: &str = match option_env!("QR_BRIDGE_UPDATE_REPO") {
    Some(r) => r,
    None => crate::brand::DEFAULT_UPDATE_REPO,
};

/// Embedded trusted release-signing public keys (hex). Private keys never live in this repo.
pub const TRUSTED_KEYS_HEX: &[&str] = &["54f2a0e041047dda2e0a0d6f1f929f2bc0dc8b18f8a3b9ff18bcedb9bbc212eb"];

pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_SIGNATURE_BYTES: usize = 512;
/// Accept manifests published up to this far in our future (clock skew tolerance).
pub const MAX_CLOCK_SKEW: Duration = Duration::from_secs(10 * 60);
/// Longest validity window a manifest may declare.
pub const MAX_VALIDITY: Duration = Duration::from_secs(400 * 24 * 3600);
/// Clocks earlier than this are considered broken (2025-01-01).
const MIN_PLAUSIBLE_TIME: u64 = 1_735_689_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    Network,
    Timeout,
    HttpStatus,
    TooLarge,
    UnsafeRedirect,
    Malformed,
    BadSignature,
    BadKeyTransition,
    Expired,
    NotYetValid,
    ClockInvalid,
    UntrustedUrl,
    Downgrade,
    NotStable,
}

impl UpdateError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Network => "update_network",
            Self::Timeout => "update_timeout",
            Self::HttpStatus => "update_http_status",
            Self::TooLarge => "update_too_large",
            Self::UnsafeRedirect => "update_unsafe_redirect",
            Self::Malformed => "update_malformed",
            Self::BadSignature => "update_bad_signature",
            Self::BadKeyTransition => "update_bad_key_transition",
            Self::Expired => "update_expired",
            Self::NotYetValid => "update_not_yet_valid",
            Self::ClockInvalid => "update_clock_invalid",
            Self::UntrustedUrl => "update_untrusted_url",
            Self::Downgrade => "update_downgrade",
            Self::NotStable => "update_not_stable",
        }
    }

    /// Network-class failures are retried; verification failures never are.
    pub fn is_network(self) -> bool {
        matches!(self, Self::Network | Self::Timeout | Self::HttpStatus)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Network | Self::HttpStatus => "Couldn't reach GitHub to check for updates.",
            Self::Timeout => "The update check timed out.",
            Self::ClockInvalid => {
                "Your system clock looks wrong, so update information can't be verified. Fix the date and time and try again."
            }
            Self::NotYetValid => "The update information is dated in the future. Check your system clock and try again.",
            Self::Expired => "The published update information has expired and can't be trusted. Try again later.",
            _ => "The update information failed verification and was ignored.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate { current: semver::Version },
    Available { version: semver::Version, release_page: String },
}

pub fn trusted_keys() -> Vec<VerifyingKey> {
    TRUSTED_KEYS_HEX.iter().filter_map(|h| parse_key(h)).collect()
}

pub fn parse_key(hex: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = decode_hex(hex)?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

pub fn encode_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn parse_sig(hex: &str) -> Option<Signature> {
    let bytes: [u8; 64] = decode_hex(hex)?.try_into().ok()?;
    Some(Signature::from_bytes(&bytes))
}

pub fn release_page_for(repo: &str, v: &semver::Version) -> String {
    format!("https://github.com/{repo}/releases/tag/v{v}")
}

/// Full verification of downloaded manifest bytes and detached signature.
pub fn verify(
    manifest_bytes: &[u8],
    signature: &[u8],
    roots: &[VerifyingKey],
    repo: &str,
    current: &semver::Version,
    now: SystemTime,
) -> Result<CheckOutcome, UpdateError> {
    if manifest_bytes.len() > MAX_MANIFEST_BYTES || signature.len() > MAX_SIGNATURE_BYTES {
        return Err(UpdateError::TooLarge);
    }
    let m: Manifest = serde_json::from_slice(manifest_bytes).map_err(|_| UpdateError::Malformed)?;
    let sig = std::str::from_utf8(signature).ok().map(str::trim).and_then(parse_sig).ok_or(UpdateError::BadSignature)?;

    // Key transitions: each must be signed by a key already trusted.
    let mut keys: Vec<VerifyingKey> = roots.to_vec();
    for t in &m.key_transitions {
        let old = parse_key(&t.old_key).ok_or(UpdateError::BadKeyTransition)?;
        let new = parse_key(&t.new_key).ok_or(UpdateError::BadKeyTransition)?;
        let tsig = parse_sig(&t.signature).ok_or(UpdateError::BadKeyTransition)?;
        if !keys.contains(&old) || old.verify_strict(&transition_message(&old, &new, t.revoke_old), &tsig).is_err() {
            return Err(UpdateError::BadKeyTransition);
        }
        if t.revoke_old {
            keys.retain(|k| k != &old);
        }
        if !keys.contains(&new) {
            keys.push(new);
        }
    }
    if !keys.iter().any(|k| k.verify_strict(manifest_bytes, &sig).is_ok()) {
        return Err(UpdateError::BadSignature);
    }

    // From here the content is authentic; now check it is fresh and well-formed.
    if m.schema != MANIFEST_SCHEMA || m.product != crate::brand::BIN {
        return Err(UpdateError::Malformed);
    }
    if m.channel != "stable" {
        return Err(UpdateError::NotStable);
    }
    check_freshness(&m, now)?;

    let version = semver::Version::parse(&m.version).map_err(|_| UpdateError::Malformed)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(UpdateError::NotStable);
    }
    let page = release_page_for(repo, &version);
    if m.release_page != page {
        return Err(UpdateError::UntrustedUrl);
    }
    if m.artifacts.is_empty() {
        return Err(UpdateError::Malformed);
    }
    let prefix = format!("https://github.com/{repo}/releases/download/v{version}/");
    for a in &m.artifacts {
        let name_ok =
            !a.name.is_empty() && a.name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b)) && !a.name.contains("..");
        if !name_ok || a.url != format!("{prefix}{}", a.name) {
            return Err(UpdateError::UntrustedUrl);
        }
        if a.sha256.len() != 64 || !a.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(UpdateError::Malformed);
        }
    }

    match version.cmp(current) {
        std::cmp::Ordering::Greater => Ok(CheckOutcome::Available { version, release_page: page }),
        std::cmp::Ordering::Equal => Ok(CheckOutcome::UpToDate { current: current.clone() }),
        std::cmp::Ordering::Less => Err(UpdateError::Downgrade),
    }
}

fn check_freshness(m: &Manifest, now: SystemTime) -> Result<(), UpdateError> {
    let now_secs = now.duration_since(SystemTime::UNIX_EPOCH).map_err(|_| UpdateError::ClockInvalid)?.as_secs();
    if now_secs < MIN_PLAUSIBLE_TIME {
        return Err(UpdateError::ClockInvalid);
    }
    let published = crate::rfc3339::parse(&m.published).ok_or(UpdateError::Malformed)?;
    let expires = crate::rfc3339::parse(&m.expires).ok_or(UpdateError::Malformed)?;
    let window = expires.duration_since(published).map_err(|_| UpdateError::Malformed)?;
    if window > MAX_VALIDITY {
        return Err(UpdateError::Malformed);
    }
    if published > now + MAX_CLOCK_SKEW {
        return Err(UpdateError::NotYetValid);
    }
    if expires <= now {
        return Err(UpdateError::Expired);
    }
    Ok(())
}

/// The complete manual check: fetch (retrying once on network failure) then verify.
pub fn check_for_updates(transport: &dyn Transport, retry_delay: Duration) -> Result<CheckOutcome, UpdateError> {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version is semver");
    check_with(transport, UPDATE_REPO, &trusted_keys(), &current, retry_delay)
}

fn check_with(
    transport: &dyn Transport,
    repo: &str,
    roots: &[VerifyingKey],
    current: &semver::Version,
    retry_delay: Duration,
) -> Result<CheckOutcome, UpdateError> {
    let fetched = match fetch_signed_manifest(transport, repo) {
        Err(e) if e.is_network() => {
            std::thread::sleep(retry_delay);
            fetch_signed_manifest(transport, repo)
        }
        r => r,
    }?;
    verify(&fetched.0, &fetched.1, roots, repo, current, SystemTime::now())
}

#[cfg(test)]
mod tests;
