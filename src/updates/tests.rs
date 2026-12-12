use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::collections::HashMap;
use std::sync::Mutex;

const REPO: &str = "acme/qr-bridge";

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn ts(s: &str) -> SystemTime {
    crate::rfc3339::parse(s).unwrap()
}

fn now() -> SystemTime {
    ts("2026-12-11T12:00:00Z")
}

fn v(s: &str) -> semver::Version {
    semver::Version::parse(s).unwrap()
}

fn manifest(version: &str) -> Manifest {
    Manifest {
        schema: 1,
        product: "qr-bridge".into(),
        channel: "stable".into(),
        version: version.into(),
        published: "2026-12-01T00:00:00Z".into(),
        expires: "2027-03-01T00:00:00Z".into(),
        release_page: format!("https://github.com/{REPO}/releases/tag/v{version}"),
        artifacts: vec![Artifact {
            name: format!("qr-bridge_{version}_amd64.deb"),
            url: format!("https://github.com/{REPO}/releases/download/v{version}/qr-bridge_{version}_amd64.deb"),
            sha256: "a".repeat(64),
        }],
        key_transitions: vec![],
    }
}

fn sign(m: &Manifest, k: &SigningKey) -> (Vec<u8>, Vec<u8>) {
    let bytes = serde_json::to_vec(m).unwrap();
    let sig = encode_hex(&k.sign(&bytes).to_bytes()).into_bytes();
    (bytes, sig)
}

fn check(m: &Manifest, signer: &SigningKey, roots: &[&SigningKey], current: &str) -> Result<CheckOutcome, UpdateError> {
    let (b, s) = sign(m, signer);
    let roots: Vec<_> = roots.iter().map(|k| k.verifying_key()).collect();
    verify(&b, &s, &roots, REPO, &v(current), now())
}

#[test]
fn newer_version_available_with_constructed_link() {
    let k = key(1);
    let r = check(&manifest("1.2.0"), &k, &[&k], "1.0.0").unwrap();
    assert_eq!(r, CheckOutcome::Available { version: v("1.2.0"), release_page: format!("https://github.com/{REPO}/releases/tag/v1.2.0") });
}

#[test]
fn same_version_is_up_to_date() {
    let k = key(1);
    assert_eq!(check(&manifest("1.0.0"), &k, &[&k], "1.0.0").unwrap(), CheckOutcome::UpToDate { current: v("1.0.0") });
}

#[test]
fn downgrade_rejected() {
    let k = key(1);
    assert_eq!(check(&manifest("0.9.0"), &k, &[&k], "1.0.0"), Err(UpdateError::Downgrade));
}

#[test]
fn prerelease_and_non_stable_channel_rejected() {
    let k = key(1);
    assert_eq!(check(&manifest("2.0.0-rc.1"), &k, &[&k], "1.0.0"), Err(UpdateError::NotStable));
    let mut m = manifest("2.0.0");
    m.channel = "beta".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::NotStable));
}

#[test]
fn wrong_key_or_tampered_bytes_rejected() {
    let (good, evil) = (key(1), key(2));
    assert_eq!(check(&manifest("2.0.0"), &evil, &[&good], "1.0.0"), Err(UpdateError::BadSignature));

    let (mut b, s) = sign(&manifest("2.0.0"), &good);
    let pos = b.windows(5).position(|w| w == b"2.0.0").unwrap();
    b[pos] = b'9';
    assert_eq!(verify(&b, &s, &[good.verifying_key()], REPO, &v("1.0.0"), now()), Err(UpdateError::BadSignature));
    // Garbage signature
    let (b, _) = sign(&manifest("2.0.0"), &good);
    assert_eq!(verify(&b, b"zz", &[good.verifying_key()], REPO, &v("1.0.0"), now()), Err(UpdateError::BadSignature));
    // No trusted keys at all fails closed
    let (b, s) = sign(&manifest("2.0.0"), &good);
    assert_eq!(verify(&b, &s, &[], REPO, &v("1.0.0"), now()), Err(UpdateError::BadSignature));
}

#[test]
fn expiry_and_clock_checks() {
    let k = key(1);
    let mut m = manifest("2.0.0");
    m.expires = "2026-12-10T00:00:00Z".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::Expired));

    let mut m = manifest("2.0.0");
    m.published = "2026-12-12T00:00:00Z".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::NotYetValid));

    let mut m = manifest("2.0.0");
    m.expires = "2030-01-01T00:00:00Z".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::Malformed), "validity window too long");

    let (b, s) = sign(&manifest("2.0.0"), &k);
    let broken_clock = ts("2001-01-01T00:00:00Z");
    assert_eq!(verify(&b, &s, &[k.verifying_key()], REPO, &v("1.0.0"), broken_clock), Err(UpdateError::ClockInvalid));
}

#[test]
fn urls_must_stay_in_repo() {
    let k = key(1);
    let mut m = manifest("2.0.0");
    m.release_page = "https://evil.example/releases/tag/v2.0.0".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::UntrustedUrl));

    for bad in [
        "https://github.com/other/repo/releases/download/v2.0.0/qr-bridge_2.0.0_amd64.deb",
        "http://github.com/acme/qr-bridge/releases/download/v2.0.0/qr-bridge_2.0.0_amd64.deb",
        "https://github.com.evil.example/acme/qr-bridge/releases/download/v2.0.0/qr-bridge_2.0.0_amd64.deb",
        "https://github.com/acme/qr-bridge/releases/download/v1.0.0/qr-bridge_2.0.0_amd64.deb",
    ] {
        let mut m = manifest("2.0.0");
        m.artifacts[0].url = bad.into();
        assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::UntrustedUrl), "{bad}");
    }
    let mut m = manifest("2.0.0");
    m.artifacts[0].name = "../x".into();
    m.artifacts[0].url = format!("https://github.com/{REPO}/releases/download/v2.0.0/../x");
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::UntrustedUrl));
}

#[test]
fn malformed_manifests_rejected() {
    let k = key(1);
    let vk = [k.verifying_key()];
    let sign_raw = |b: &[u8]| encode_hex(&k.sign(b).to_bytes()).into_bytes();
    for raw in [&b"not json"[..], br#"{"schema":1}"#, br#"[]"#] {
        assert_eq!(verify(raw, &sign_raw(raw), &vk, REPO, &v("1.0.0"), now()), Err(UpdateError::Malformed));
    }
    // Unknown security-relevant field
    let mut j = serde_json::to_value(manifest("2.0.0")).unwrap();
    j["mirror_url"] = "https://evil.example".into();
    let b = serde_json::to_vec(&j).unwrap();
    assert_eq!(verify(&b, &sign_raw(&b), &vk, REPO, &v("1.0.0"), now()), Err(UpdateError::Malformed));

    let mut m = manifest("2.0.0");
    m.artifacts[0].sha256 = "XYZ".into();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::Malformed));
    let mut m = manifest("2.0.0");
    m.schema = 2;
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::Malformed));
    let mut m = manifest("2.0.0");
    m.artifacts.clear();
    assert_eq!(check(&m, &k, &[&k], "1.0.0"), Err(UpdateError::Malformed));
}

#[test]
fn oversized_inputs_rejected() {
    let k = key(1);
    let big = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert_eq!(verify(&big, b"00", &[k.verifying_key()], REPO, &v("1.0.0"), now()), Err(UpdateError::TooLarge));
}

fn transition(old: &SigningKey, new: &SigningKey, revoke: bool, signer: &SigningKey) -> KeyTransition {
    let msg = transition_message(&old.verifying_key(), &new.verifying_key(), revoke);
    KeyTransition {
        old_key: encode_hex(old.verifying_key().as_bytes()),
        new_key: encode_hex(new.verifying_key().as_bytes()),
        revoke_old: revoke,
        signature: encode_hex(&signer.sign(&msg).to_bytes()),
    }
}

#[test]
fn key_rotation_authorized_by_trusted_key() {
    let (root, next, third) = (key(1), key(2), key(3));
    let mut m = manifest("2.0.0");
    m.key_transitions = vec![transition(&root, &next, true, &root)];
    assert!(matches!(check(&m, &next, &[&root], "1.0.0"), Ok(CheckOutcome::Available { .. })));
    // Revoked root can no longer sign once the transition is present.
    assert_eq!(check(&m, &root, &[&root], "1.0.0"), Err(UpdateError::BadSignature));
    // Chained rotation
    m.key_transitions.push(transition(&next, &third, false, &next));
    assert!(check(&m, &third, &[&root], "1.0.0").is_ok());
}

#[test]
fn unauthorized_key_transition_rejected() {
    let (root, attacker) = (key(1), key(9));
    let mut m = manifest("2.0.0");
    // Self-signed transition from an untrusted key
    m.key_transitions = vec![transition(&attacker, &attacker, false, &attacker)];
    assert_eq!(check(&m, &attacker, &[&root], "1.0.0"), Err(UpdateError::BadKeyTransition));
    // Claims to be from root but signed by attacker
    m.key_transitions = vec![transition(&root, &attacker, false, &attacker)];
    assert_eq!(check(&m, &attacker, &[&root], "1.0.0"), Err(UpdateError::BadKeyTransition));
    // Revoke flag flipped after signing
    let mut t = transition(&root, &attacker, false, &root);
    t.revoke_old = true;
    m.key_transitions = vec![t];
    assert_eq!(check(&m, &attacker, &[&root], "1.0.0"), Err(UpdateError::BadKeyTransition));
}

#[test]
fn embedded_keys_parse() {
    assert_eq!(trusted_keys().len(), TRUSTED_KEYS_HEX.len());
}

// ---------- fetch layer ----------

struct FakeTransport {
    routes: HashMap<String, (u16, Option<String>, Vec<u8>)>,
    calls: Mutex<Vec<String>>,
    fail_first: Mutex<u32>,
}

impl FakeTransport {
    fn new() -> Self {
        Self { routes: HashMap::new(), calls: Mutex::new(vec![]), fail_first: Mutex::new(0) }
    }
    fn route(mut self, url: &str, status: u16, loc: Option<&str>, body: &[u8]) -> Self {
        self.routes.insert(url.into(), (status, loc.map(Into::into), body.to_vec()));
        self
    }
}

impl Transport for FakeTransport {
    fn get(&self, url: &str, limit: usize) -> Result<HttpResponse, NetError> {
        self.calls.lock().unwrap().push(url.into());
        let mut f = self.fail_first.lock().unwrap();
        if *f > 0 {
            *f -= 1;
            return Err(NetError::Connect);
        }
        let (status, location, body) = self.routes.get(url).cloned().ok_or(NetError::Connect)?;
        if body.len() > limit {
            return Err(NetError::TooLarge);
        }
        Ok(HttpResponse { status, location, body })
    }
}

fn latest(name: &str) -> String {
    format!("https://github.com/{REPO}/releases/latest/download/{name}")
}

#[test]
fn follows_safe_github_redirects() {
    let t = FakeTransport::new()
        .route(&latest("qr-bridge-manifest.json"), 302, Some("/acme/qr-bridge/releases/download/v2.0.0/qr-bridge-manifest.json"), b"")
        .route(
            &format!("https://github.com/{REPO}/releases/download/v2.0.0/qr-bridge-manifest.json"),
            302,
            Some("https://release-assets.githubusercontent.com/abc?sig=1"),
            b"",
        )
        .route("https://release-assets.githubusercontent.com/abc?sig=1", 200, None, b"{}")
        .route(&latest("qr-bridge-manifest.json.sig"), 200, None, b"00");
    let (m, s) = fetch_signed_manifest(&t, REPO).unwrap();
    assert_eq!((m.as_slice(), s.as_slice()), (&b"{}"[..], &b"00"[..]));
}

#[test]
fn rejects_unsafe_redirects() {
    for loc in [
        "https://evil.example/x",
        "http://release-assets.githubusercontent.com/x",
        "https://github.com/other/repo/releases/download/v1/x",
        "https://github.com:8443/acme/qr-bridge/releases/x",
        "https://user@release-assets.githubusercontent.com/x",
        "file:///etc/passwd",
    ] {
        let t = FakeTransport::new().route(&latest("qr-bridge-manifest.json"), 302, Some(loc), b"");
        assert_eq!(fetch_signed_manifest(&t, REPO).unwrap_err(), UpdateError::UnsafeRedirect, "{loc}");
    }
    // Missing Location
    let t = FakeTransport::new().route(&latest("qr-bridge-manifest.json"), 302, None, b"");
    assert_eq!(fetch_signed_manifest(&t, REPO).unwrap_err(), UpdateError::UnsafeRedirect);
    // Redirect loop
    let u = latest("qr-bridge-manifest.json");
    let t = FakeTransport::new().route(&u, 302, Some(&u), b"");
    assert_eq!(fetch_signed_manifest(&t, REPO).unwrap_err(), UpdateError::UnsafeRedirect);
}

#[test]
fn http_errors_and_oversize() {
    let t = FakeTransport::new().route(&latest("qr-bridge-manifest.json"), 404, None, b"");
    assert_eq!(fetch_signed_manifest(&t, REPO).unwrap_err(), UpdateError::HttpStatus);
    let t = FakeTransport::new().route(&latest("qr-bridge-manifest.json"), 200, None, &vec![b'x'; MAX_MANIFEST_BYTES + 1]);
    assert_eq!(fetch_signed_manifest(&t, REPO).unwrap_err(), UpdateError::TooLarge);
}

#[test]
fn network_failure_retried_once() {
    let k = key(1);
    let (b, s) = sign(&manifest("0.2.0"), &k);
    let t = FakeTransport::new().route(&latest("qr-bridge-manifest.json"), 200, None, &b).route(
        &latest("qr-bridge-manifest.json.sig"),
        200,
        None,
        &s,
    );
    let v = semver::Version::new(0, 1, 0);
    *t.fail_first.lock().unwrap() = 1;
    let r = check_with(&t, REPO, &[k.verifying_key()], &v, Duration::from_millis(1));
    assert!(matches!(r, Ok(CheckOutcome::Available { .. })), "{r:?}");
    assert_eq!(t.calls.lock().unwrap().len(), 3, "failed manifest, retried manifest, signature");

    *t.fail_first.lock().unwrap() = 2;
    assert_eq!(check_with(&t, REPO, &[k.verifying_key()], &v, Duration::from_millis(1)), Err(UpdateError::Network));

    // Signed by a key the app does not embed: fails closed.
    assert_eq!(check_with(&t, REPO, &[key(2).verifying_key()], &v, Duration::from_millis(1)), Err(UpdateError::BadSignature));
}

// ---------- real transport against a local server ----------

fn serve_once(response: Vec<u8>, delay: Duration) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            use std::io::{Read, Write};
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            std::thread::sleep(delay);
            let _ = s.write_all(&response);
        }
    });
    format!("http://{addr}/")
}

#[test]
fn real_transport_times_out() {
    let url = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(), Duration::from_secs(3));
    let t = UreqTransport::new(Duration::from_millis(300));
    let start = std::time::Instant::now();
    assert_eq!(t.get(&url, 100).err(), Some(NetError::Timeout));
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn real_transport_enforces_size_limit_without_content_length() {
    let mut resp = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
    resp.extend(vec![b'x'; 5000]);
    let url = serve_once(resp, Duration::ZERO);
    let t = UreqTransport::new(Duration::from_secs(5));
    assert_eq!(t.get(&url, 1000).err(), Some(NetError::TooLarge));
}

#[test]
fn real_transport_reports_a_cut_connection_as_network_error() {
    let url = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npartial".to_vec(), Duration::ZERO);
    let t = UreqTransport::new(Duration::from_secs(5));
    assert_eq!(t.get(&url, 4096).err(), Some(NetError::Connect));
}

#[test]
fn real_transport_does_not_follow_redirects() {
    let url = serve_once(b"HTTP/1.1 302 Found\r\nLocation: https://evil.example/\r\nContent-Length: 0\r\n\r\n".to_vec(), Duration::ZERO);
    let t = UreqTransport::new(Duration::from_secs(5));
    let r = t.get(&url, 100).unwrap();
    assert_eq!((r.status, r.location.as_deref()), (302, Some("https://evil.example/")));
}
