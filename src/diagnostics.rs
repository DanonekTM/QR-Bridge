//! Safe structured logging. Disabled by default.
//!
//! The API only accepts `&'static str` codes and numeric/bool values, so URLs, clipboard
//! content, QR payloads and arbitrary error strings cannot be logged by construction.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// New files are readable only by the user (unix); Windows profiles are already per-user.
pub fn private_file(o: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(o, 0o600);
    o
}

const MAX_LOG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub enum Category {
    Lifecycle,
    Shortcut,
    Clipboard,
    Qr,
    Popup,
    Tray,
    Instance,
    Config,
    Update,
    Platform,
}

/// A value that is safe to log.
#[derive(Debug, Clone, Copy)]
pub enum Safe {
    Code(&'static str),
    Num(u64),
    Bool(bool),
}

impl From<&'static str> for Safe {
    fn from(s: &'static str) -> Self {
        Safe::Code(s)
    }
}
impl From<u64> for Safe {
    fn from(n: u64) -> Self {
        Safe::Num(n)
    }
}
impl From<bool> for Safe {
    fn from(b: bool) -> Self {
        Safe::Bool(b)
    }
}

struct Sink {
    path: PathBuf,
    file: File,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Enable or disable debug logging to `<dir>/<bin>.log`.
pub fn configure(enabled: bool, dir: &Path) {
    let mut sink = SINK.lock().unwrap_or_else(|p| p.into_inner());
    *sink = None;
    if !enabled {
        return;
    }
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join(format!("{}.log", crate::brand::BIN));
    if let Ok(file) = private_file(OpenOptions::new().create(true).append(true)).open(&path) {
        *sink = Some(Sink { path, file });
    }
}

pub fn enabled() -> bool {
    SINK.lock().map(|s| s.is_some()).unwrap_or(false)
}

/// Log an event with optional safe fields.
pub fn event(cat: Category, code: &'static str, fields: &[(&'static str, Safe)]) {
    let mut guard = SINK.lock().unwrap_or_else(|p| p.into_inner());
    let Some(sink) = guard.as_mut() else { return };
    let line = format_line(SystemTime::now(), cat, code, fields);
    if sink.file.metadata().map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let old = sink.path.with_extension("log.old");
        let _ = fs::rename(&sink.path, old);
        if let Ok(f) = private_file(OpenOptions::new().create(true).append(true)).open(&sink.path) {
            sink.file = f;
        }
    }
    let _ = sink.file.write_all(line.as_bytes());
}

fn format_line(t: SystemTime, cat: Category, code: &'static str, fields: &[(&'static str, Safe)]) -> String {
    let mut s = format!("{} {:?} {}", crate::rfc3339::format_millis(t), cat, code);
    for (k, v) in fields {
        match v {
            Safe::Code(c) => s.push_str(&format!(" {k}={c}")),
            Safe::Num(n) => s.push_str(&format!(" {k}={n}")),
            Safe::Bool(b) => s.push_str(&format!(" {k}={b}")),
        }
    }
    s.push('\n');
    s
}

/// Convenience macro: `log_event!(Category::Qr, "generated", version = 3u64)`.
#[macro_export]
macro_rules! log_event {
    ($cat:expr, $code:literal $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::diagnostics::event($cat, $code, &[$((stringify!($k), $crate::diagnostics::Safe::from($v))),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_only_safe_fields() {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let line = format_line(
            t,
            Category::Qr,
            "generated",
            &[("version", Safe::Num(3)), ("ok", Safe::Bool(true)), ("err", Safe::Code("qr_internal"))],
        );
        assert_eq!(line, "2023-11-14T22:13:20.000Z Qr generated version=3 ok=true err=qr_internal\n");
    }

    #[test]
    fn disabled_by_default_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        event(Category::Lifecycle, "x", &[]);
        assert!(!dir.path().join(format!("{}.log", crate::brand::BIN)).exists());
    }
}
