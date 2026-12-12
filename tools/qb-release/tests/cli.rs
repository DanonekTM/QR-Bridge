//! The release commands as release.yml runs them, with a throwaway key.

use std::path::Path;
use std::process::{Command, Output};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_qb-release"))
        .args(args)
        .current_dir(dir)
        .env("QB_SIGNING_KEY_FILE", dir.join("key"))
        .env_remove("QB_KEY_TRANSITIONS")
        .output()
        .unwrap()
}

#[test]
fn a_release_signed_with_an_unknown_key_is_rejected() {
    let dir = std::env::temp_dir().join(format!("qb-release-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.msi"), "installer").unwrap();

    assert!(run(&dir, &["keygen", "key"]).status.success());
    let key = std::fs::read(dir.join("key")).unwrap();
    assert!(!run(&dir, &["keygen", "key"]).status.success(), "an existing key is never overwritten");
    assert_eq!(std::fs::read(dir.join("key")).unwrap(), key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("key")).unwrap().permissions().mode() & 0o777, 0o600);
    }

    assert!(!run(&dir, &["manifest", "1.0.0-beta.1", "395", "app.msi"]).status.success(), "no pre-releases");
    let m = run(&dir, &["manifest", "1.0.0", "395", "app.msi"]);
    assert!(m.status.success());
    std::fs::write(dir.join("m.json"), m.stdout).unwrap();
    assert!(run(&dir, &["sign", "m.json"]).status.success());

    let v = run(&dir, &["verify", "m.json", "0.0.0"]);
    assert!(!v.status.success(), "only the keys built into the app are trusted");
    assert!(!String::from_utf8_lossy(&v.stdout).contains("app.msi"), "files are not called OK when the signature is bad");
    std::fs::remove_dir_all(&dir).unwrap();
}
