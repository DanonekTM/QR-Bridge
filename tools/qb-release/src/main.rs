//! Maintainer tool: generate keys, build and sign QR-Bridge release manifests.
//!
//! The private key is read from the file named by `QB_SIGNING_KEY_FILE` or from the
//! `QB_SIGNING_KEY` environment variable (hex). It is never printed.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use ed25519_dalek::{Signer, SigningKey};
use qr_bridge::updates::{self, Artifact, KeyTransition, MANIFEST_SCHEMA, Manifest, transition_message};
use sha2::{Digest, Sha256};

const USAGE: &str = "qb-release <command>

  keygen <private-key-out>            Write a new private key (mode 0600); print the public key.
  pubkey                              Print the public key of the signing key.
  manifest <version> <days-valid> <file>...
                                      Print a manifest for the given release files.
                                      Repo from QR_BRIDGE_UPDATE_REPO or the built-in default.
  sign <manifest.json>                Write <manifest.json>.sig (detached, hex).
  transition <new-pubkey-hex> <revoke-old: true|false>
                                      Print a key-transition entry signed by the current key.
  verify <manifest.json> <current-version>
                                      Verify like the app does (embedded keys), then check the
                                      hashes of the release files in the manifest's folder.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match a.as_slice() {
        ["keygen", out] => keygen(Path::new(out)),
        ["pubkey"] => load_key().map(|k| println!("{}", updates::encode_hex(k.verifying_key().as_bytes()))),
        ["manifest", version, days, files @ ..] if !files.is_empty() => manifest(version, days, files),
        ["sign", path] => sign(Path::new(path)),
        ["transition", new, revoke] => transition(new, revoke),
        ["verify", path, current] => verify(Path::new(path), current),
        _ => Err(USAGE.to_string()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn keygen(out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!("{} already exists; refusing to overwrite a key", out.display()));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("random: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::io::Write::write_all(&mut f, updates::encode_hex(&seed).as_bytes()).map_err(|e| e.to_string())?;
    println!("{}", updates::encode_hex(key.verifying_key().as_bytes()));
    Ok(())
}

fn load_key() -> Result<SigningKey, String> {
    let hex = if let Ok(p) = std::env::var("QB_SIGNING_KEY_FILE") {
        std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?
    } else {
        std::env::var("QB_SIGNING_KEY").map_err(|_| "set QB_SIGNING_KEY_FILE or QB_SIGNING_KEY".to_string())?
    };
    let seed: [u8; 32] = updates::decode_hex(hex.trim()).and_then(|b| b.try_into().ok()).ok_or("signing key is not 32 bytes of hex")?;
    Ok(SigningKey::from_bytes(&seed))
}

fn manifest(version: &str, days: &str, files: &[&str]) -> Result<(), String> {
    let v = semver::Version::parse(version).map_err(|e| format!("version: {e}"))?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err("only stable versions are published to the update channel".into());
    }
    let days: u64 = days.parse().map_err(|_| "days-valid must be a number")?;
    let repo = updates::UPDATE_REPO;
    let now = SystemTime::now();
    let mut artifacts = Vec::new();
    for f in files {
        let p = Path::new(f);
        let name = p.file_name().and_then(|n| n.to_str()).ok_or("bad file name")?.to_string();
        let bytes = std::fs::read(p).map_err(|e| format!("{f}: {e}"))?;
        artifacts.push(Artifact {
            url: format!("https://github.com/{repo}/releases/download/v{v}/{name}"),
            sha256: updates::encode_hex(&Sha256::digest(&bytes)),
            name,
        });
    }
    let m = Manifest {
        schema: MANIFEST_SCHEMA,
        product: qr_bridge::brand::BIN.into(),
        channel: "stable".into(),
        version: v.to_string(),
        published: qr_bridge::rfc3339::format_seconds(now),
        expires: qr_bridge::rfc3339::format_seconds(now + Duration::from_secs(days * 86400)),
        release_page: updates::release_page_for(repo, &v),
        artifacts,
        key_transitions: transitions_from_env()?,
    };
    println!("{}", serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?);
    Ok(())
}

/// Optional `QB_KEY_TRANSITIONS` file: a JSON array of transition entries.
fn transitions_from_env() -> Result<Vec<KeyTransition>, String> {
    match std::env::var("QB_KEY_TRANSITIONS") {
        Ok(p) => serde_json::from_slice(&std::fs::read(&p).map_err(|e| format!("{p}: {e}"))?).map_err(|e| format!("{p}: {e}")),
        Err(_) => Ok(Vec::new()),
    }
}

fn sign(path: &Path) -> Result<(), String> {
    let key = load_key()?;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sig = key.sign(&bytes);
    let out = path.with_extension("json.sig");
    std::fs::write(&out, updates::encode_hex(&sig.to_bytes())).map_err(|e| e.to_string())?;
    eprintln!("wrote {}", out.display());
    Ok(())
}

fn transition(new: &str, revoke: &str) -> Result<(), String> {
    let key = load_key()?;
    let new_key = updates::parse_key(new).ok_or("new key is not a valid public key")?;
    let revoke_old = revoke.parse::<bool>().map_err(|_| "revoke-old must be true or false")?;
    let old = key.verifying_key();
    let t = KeyTransition {
        old_key: updates::encode_hex(old.as_bytes()),
        new_key: new.to_string(),
        revoke_old,
        signature: updates::encode_hex(&key.sign(&transition_message(&old, &new_key, revoke_old)).to_bytes()),
    };
    println!("{}", serde_json::to_string_pretty(&t).map_err(|e| e.to_string())?);
    Ok(())
}

fn verify(path: &Path, current: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let sig = std::fs::read(path.with_extension("json.sig")).map_err(|e| e.to_string())?;
    let current = semver::Version::parse(current).map_err(|e| e.to_string())?;
    let r = updates::verify(&bytes, &sig, &updates::trusted_keys(), updates::UPDATE_REPO, &current, SystemTime::now());
    match r {
        Ok(o) => println!("Signature OK: {o:?}"),
        Err(e) => return Err(format!("FAILED: {} ({})", e.message(), e.code())),
    }
    let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    check_files(path.parent().unwrap_or(Path::new("")), &m.artifacts)
}

/// Compare the files in `dir` with the signed hashes. Missing files are listed, not an error,
/// because people download one installer; finding none at all is an error.
fn check_files(dir: &Path, artifacts: &[Artifact]) -> Result<(), String> {
    let mut checked = 0;
    for a in artifacts {
        match std::fs::read(dir.join(&a.name)) {
            Ok(b) if updates::encode_hex(&Sha256::digest(&b)) == a.sha256 => {
                println!("{}: OK", a.name);
                checked += 1;
            }
            Ok(_) => return Err(format!("FAILED: {} does not match the signed hash. Do not install it.", a.name)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("{}: not in this folder, not checked", a.name),
            Err(e) => return Err(format!("{}: {e}", a.name)),
        }
    }
    if checked == 0 {
        return Err("FAILED: no release file is next to the manifest, so no file was checked.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_or_missing_files_fail() {
        let dir = std::env::temp_dir().join(format!("qb-release-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = |name: &str| Artifact { name: name.into(), url: String::new(), sha256: updates::encode_hex(&Sha256::digest(b"good")) };
        let files = [a("app.msi"), a("app.deb")];
        assert!(check_files(&dir, &files).is_err(), "nothing to check");
        std::fs::write(dir.join("app.msi"), "good").unwrap();
        assert!(check_files(&dir, &files).is_ok(), "one download is enough");
        std::fs::write(dir.join("app.deb"), "evil").unwrap();
        assert!(check_files(&dir, &files).is_err(), "changed file");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
