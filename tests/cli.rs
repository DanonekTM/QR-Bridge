//! Command-line options that answer without starting the app.

use std::process::{Command, Output};

fn run(arg: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_qr-bridge")).arg(arg).output().unwrap()
}

#[test]
fn version_and_help_print_and_exit() {
    let v = run("--version");
    assert!(v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).contains(env!("CARGO_PKG_VERSION")));
    let h = run("--help");
    assert!(h.status.success());
    assert!(String::from_utf8_lossy(&h.stdout).contains("--trigger"));
}

#[test]
fn unknown_option_is_an_error_and_does_not_start_the_app() {
    let o = run("--nonsense");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("Unknown option: --nonsense"));
}
