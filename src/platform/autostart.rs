//! Optional launch-at-login. Only ever touches the entry QR-Bridge itself owns:
//! - Linux: `~/.config/autostart/<APP_ID>.desktop` (marked `X-<NAME>-Owned=true`)
//! - macOS: `~/Library/LaunchAgents/<APP_ID>.plist`
//! - Windows: value `<NAME>` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`

use super::Status;
#[cfg(not(windows))]
use std::path::{Path, PathBuf};

pub use crate::brand::APP_ID;
/// Marks the Linux autostart entry as ours.
#[cfg(not(windows))]
const MARKER: &str = concat!("X-", app_name!(), "-Owned=true");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartError {
    NoHome,
    NoExecutable,
    Write,
    Remove,
    /// An entry exists that QR-Bridge did not create; we leave it alone.
    NotOwned,
}

impl AutostartError {
    pub fn code(self) -> &'static str {
        match self {
            Self::NoHome => "autostart_no_home",
            Self::NoExecutable => "autostart_no_exe",
            Self::Write => "autostart_write",
            Self::Remove => "autostart_remove",
            Self::NotOwned => "autostart_not_owned",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::NoHome => "Couldn't find your home folder to set up launch at login.",
            Self::NoExecutable => concat!("Couldn't determine where ", app_name!(), " is installed."),
            Self::Write => "Couldn't create the launch-at-login entry.",
            Self::Remove => "Couldn't remove the launch-at-login entry.",
            Self::NotOwned => concat!("A launch-at-login entry exists that ", app_name!(), " didn't create, so it was left unchanged."),
        }
    }
}

pub fn status() -> Status {
    if cfg!(any(windows, target_os = "macos", unix)) { Status::Available } else { Status::Unavailable("Not supported on this platform.") }
}

pub fn set_enabled(enabled: bool) -> Result<(), AutostartError> {
    let exe = std::env::current_exe().map_err(|_| AutostartError::NoExecutable)?;
    imp::set(enabled, &exe)
}

pub fn is_enabled() -> bool {
    imp::is_enabled()
}

// ---------------- Linux / BSD (XDG) ----------------
#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;

    fn path() -> Result<PathBuf, AutostartError> {
        let base = directories::BaseDirs::new().ok_or(AutostartError::NoHome)?;
        Ok(entry_path(base.config_dir()))
    }
    pub fn set(enabled: bool, exe: &Path) -> Result<(), AutostartError> {
        let p = path()?;
        if enabled { write_owned(&p, &desktop_entry(exe), MARKER) } else { remove_owned(&p, MARKER) }
    }
    pub fn is_enabled() -> bool {
        path().ok().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.contains(MARKER))
    }
}

#[cfg(not(windows))]
pub fn entry_path(config_dir: &Path) -> PathBuf {
    config_dir.join("autostart").join(format!("{APP_ID}.desktop"))
}

/// XDG desktop entry. `TryExec` makes the entry inert if the app is uninstalled.
#[cfg(not(windows))]
pub fn desktop_entry(exe: &Path) -> String {
    let exe = exe.to_string_lossy();
    // Linux reports the running program this way after a package upgrade replaced it.
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
    let quoted = exec_quote(exe);
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment=Show a QR code for a copied link\nExec={quoted}\nTryExec={}\nIcon={icon}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n{MARKER}\n",
        exe.replace('\n', ""),
        name = crate::brand::NAME,
        icon = crate::brand::BIN
    )
}

#[cfg(not(windows))]
fn exec_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars().filter(|c| *c != '\n') {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[cfg(not(windows))]
fn write_owned(p: &Path, contents: &str, marker: &str) -> Result<(), AutostartError> {
    if p.exists() && !std::fs::read_to_string(p).is_ok_and(|t| t.contains(marker)) {
        return Err(AutostartError::NotOwned);
    }
    std::fs::create_dir_all(p.parent().ok_or(AutostartError::Write)?).map_err(|_| AutostartError::Write)?;
    std::fs::write(p, contents).map_err(|_| AutostartError::Write)
}

#[cfg(not(windows))]
fn remove_owned(p: &Path, marker: &str) -> Result<(), AutostartError> {
    match std::fs::read_to_string(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(AutostartError::Remove),
        Ok(t) if !t.contains(marker) => Err(AutostartError::NotOwned),
        Ok(_) => std::fs::remove_file(p).map_err(|_| AutostartError::Remove),
    }
}

// ---------------- macOS (LaunchAgent) ----------------
#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    fn path() -> Result<PathBuf, AutostartError> {
        let base = directories::BaseDirs::new().ok_or(AutostartError::NoHome)?;
        Ok(base.home_dir().join("Library/LaunchAgents").join(format!("{APP_ID}.plist")))
    }
    pub fn set(enabled: bool, exe: &Path) -> Result<(), AutostartError> {
        let p = path()?;
        let marker = format!("<key>Label</key><string>{APP_ID}</string>");
        if enabled { write_owned(&p, &launch_agent_plist(exe), &marker) } else { remove_owned(&p, &marker) }
    }
    pub fn is_enabled() -> bool {
        path().map(|p| p.exists()).unwrap_or(false)
    }
}

#[cfg(not(windows))]
pub fn launch_agent_plist(exe: &Path) -> String {
    let esc = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{APP_ID}</string>
  <key>ProgramArguments</key><array><string>{esc}</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    )
}

// ---------------- Windows (HKCU Run) ----------------
#[cfg(windows)]
mod imp {
    use super::*;
    use std::path::Path;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE: &str = crate::brand::NAME;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn set(enabled: bool, exe: &Path) -> Result<(), AutostartError> {
        let (key, value) = (w(RUN), w(VALUE));
        unsafe {
            if enabled {
                let data = w(&format!("\"{}\"", exe.display()));
                let rc =
                    RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
                if rc == ERROR_SUCCESS { Ok(()) } else { Err(AutostartError::Write) }
            } else {
                let rc = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr());
                if rc == ERROR_SUCCESS || rc == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                    Ok(())
                } else {
                    Err(AutostartError::Remove)
                }
            }
        }
    }

    pub fn is_enabled() -> bool {
        let (key, value) = (w(RUN), w(VALUE));
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == ERROR_SUCCESS
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_quotes_and_is_owned() {
        let e = desktop_entry(Path::new("/opt/QR Bridge/qr\"bridge$"));
        assert!(e.contains("Exec=\"/opt/QR Bridge/qr\\\"bridge\\$\"\n"));
        assert!(e.contains("TryExec=/opt/QR Bridge/qr\"bridge$\n"));
        assert!(e.contains(MARKER));
    }

    #[test]
    fn desktop_entry_after_an_upgrade_uses_the_real_path() {
        let e = desktop_entry(Path::new("/usr/bin/qr-bridge (deleted)"));
        assert_eq!(e, desktop_entry(Path::new("/usr/bin/qr-bridge")));
    }

    #[test]
    fn only_removes_owned_entries() {
        let d = tempfile::tempdir().unwrap();
        let p = entry_path(d.path());
        write_owned(&p, &desktop_entry(Path::new("/usr/bin/qr-bridge")), MARKER).unwrap();
        remove_owned(&p, MARKER).unwrap();
        assert!(!p.exists());
        remove_owned(&p, MARKER).unwrap(); // idempotent

        std::fs::write(&p, "[Desktop Entry]\nExec=something-else\n").unwrap();
        assert_eq!(remove_owned(&p, MARKER), Err(AutostartError::NotOwned));
        assert_eq!(write_owned(&p, "x", MARKER), Err(AutostartError::NotOwned));
        assert!(p.exists(), "foreign entry untouched");
    }

    #[test]
    fn plist_escapes() {
        let p = launch_agent_plist(Path::new("/Applications/A&B.app/Contents/MacOS/qr-bridge"));
        assert!(p.contains("A&amp;B.app"));
        assert!(p.contains(APP_ID));
    }
}
