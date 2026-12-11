//! Network fetching with strict host, redirect, size and time limits.
//! Requests carry no cookies, identifiers or user data.

use std::io::Read;
use std::time::Duration;

use super::{MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES, UpdateError};

pub const MANIFEST_NAME: &str = concat!(env!("CARGO_PKG_NAME"), "-manifest.json");
pub const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HOPS: usize = 4;
/// Hosts GitHub uses to serve release assets after redirecting from github.com.
const ASSET_HOSTS: &[&str] = &["release-assets.githubusercontent.com", "objects.githubusercontent.com"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetError {
    Connect,
    Timeout,
    TooLarge,
}

pub struct HttpResponse {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// One HTTP GET without following redirects, reading at most `limit` body bytes.
pub trait Transport: Send + Sync {
    fn get(&self, url: &str, limit: usize) -> Result<HttpResponse, NetError>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    pub fn new(timeout: Duration) -> Self {
        // shortcut: ring has no post-quantum key exchange; classic X25519 TLS is fine for a signed manifest. Switch provider if ring gains PQ.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .user_agent(concat!(app_name!(), "-update-check"))
            .build()
            .into();
        Self { agent }
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, limit: usize) -> Result<HttpResponse, NetError> {
        let map = |e: ureq::Error| match e {
            ureq::Error::Timeout(_) => NetError::Timeout,
            ureq::Error::BodyExceedsLimit(_) => NetError::TooLarge,
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => NetError::Timeout,
            _ => NetError::Connect,
        };
        let mut resp = self.agent.get(url).call().map_err(map)?;
        let status = resp.status().as_u16();
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let mut body = Vec::new();
        if status == 200 {
            // Read one byte past the limit so oversize is detected even without Content-Length.
            resp.body_mut()
                .with_config()
                .limit(limit as u64 + 1)
                .reader()
                .take(limit as u64 + 1)
                .read_to_end(&mut body)
                .map_err(|e| if e.kind() == std::io::ErrorKind::TimedOut { NetError::Timeout } else { NetError::TooLarge })?;
            if body.len() > limit {
                return Err(NetError::TooLarge);
            }
        }
        Ok(HttpResponse { status, location, body })
    }
}

impl From<NetError> for UpdateError {
    fn from(e: NetError) -> Self {
        match e {
            NetError::Connect => UpdateError::Network,
            NetError::Timeout => UpdateError::Timeout,
            NetError::TooLarge => UpdateError::TooLarge,
        }
    }
}

/// Is `url` an acceptable hop for `repo`'s release assets?
pub fn allowed_url(url: &str, repo: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if u.scheme() != "https" || u.port().is_some() || !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    match u.host_str() {
        Some("github.com") => u.path().starts_with(&format!("/{repo}/releases/")),
        Some(h) => ASSET_HOSTS.contains(&h),
        None => false,
    }
}

fn get_following(t: &dyn Transport, start: &str, repo: &str, limit: usize) -> Result<Vec<u8>, UpdateError> {
    let mut url = start.to_owned();
    for _ in 0..=MAX_HOPS {
        if !allowed_url(&url, repo) {
            return Err(UpdateError::UnsafeRedirect);
        }
        let r = t.get(&url, limit)?;
        match r.status {
            200 => return Ok(r.body),
            301 | 302 | 303 | 307 | 308 => {
                let loc = r.location.ok_or(UpdateError::UnsafeRedirect)?;
                // Resolve relative Location against the current URL, then re-validate.
                url = url::Url::parse(&url).and_then(|b| b.join(&loc)).map_err(|_| UpdateError::UnsafeRedirect)?.into();
            }
            _ => return Err(UpdateError::HttpStatus),
        }
    }
    Err(UpdateError::UnsafeRedirect)
}

/// Fetch the latest stable release's manifest and its detached signature.
/// GitHub's `releases/latest` never points at drafts or pre-releases.
pub fn fetch_signed_manifest(t: &dyn Transport, repo: &str) -> Result<(Vec<u8>, Vec<u8>), UpdateError> {
    let base = format!("https://github.com/{repo}/releases/latest/download/{MANIFEST_NAME}");
    let manifest = get_following(t, &base, repo, MAX_MANIFEST_BYTES)?;
    // shortcut: fetched via `latest` separately; a release published in between yields a
    // signature mismatch (fails closed, the user retries).
    let sig = get_following(t, &format!("{base}.sig"), repo, MAX_SIGNATURE_BYTES)?;
    Ok((manifest, sig))
}

/// Real-network checks against github.com; run with `cargo test -- --ignored network`.
#[cfg(test)]
mod network_tests {
    use super::*;

    // A small, long-lived public release asset (GitHub serves it via a redirect to its asset host).
    const REPO: &str = "BurntSushi/ripgrep";
    const ASSET: &str =
        "https://github.com/BurntSushi/ripgrep/releases/download/14.1.1/ripgrep-14.1.1-x86_64-unknown-linux-musl.tar.gz.sha256";

    #[test]
    #[ignore = "network"]
    fn network_real_release_asset_follows_redirect_over_tls() {
        let body = get_following(&UreqTransport::new(TIMEOUT), ASSET, REPO, 1024).expect("fetch");
        assert!(String::from_utf8_lossy(&body).contains("ripgrep-14.1.1"));
    }

    #[test]
    #[ignore = "network"]
    fn network_missing_manifest_is_an_error() {
        assert_eq!(fetch_signed_manifest(&UreqTransport::new(TIMEOUT), REPO).err(), Some(UpdateError::HttpStatus));
    }

    #[test]
    #[ignore = "network"]
    fn network_redirect_to_other_repo_is_refused() {
        // Same asset, but we claim to trust a different repository: the very first URL is refused.
        assert_eq!(get_following(&UreqTransport::new(TIMEOUT), ASSET, "acme/other", 1024).err(), Some(UpdateError::UnsafeRedirect));
    }
}
