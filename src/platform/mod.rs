//! Platform capability detection, accessibility preferences, cursor-monitor lookup,
//! and launch-at-login integration.

pub mod autostart;
pub mod cursor;
pub mod prefs;

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Windows,
    MacOs,
    X11,
    /// Wayland session without XWayland: windows are native Wayland windows.
    Wayland,
    /// Wayland session with XWayland: our window runs as an X11 window (see main.rs).
    XWayland,
    UnknownLinux,
}

impl Session {
    pub fn detect() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            let t = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
            let display = std::env::var_os("DISPLAY").is_some();
            if t == "wayland" || std::env::var_os("WAYLAND_DISPLAY").is_some() {
                if display { Self::XWayland } else { Self::Wayland }
            } else if t == "x11" || std::env::var_os("DISPLAY").is_some() {
                Self::X11
            } else {
                Self::UnknownLinux
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "macOS",
            Self::X11 => "Linux (X11)",
            Self::Wayland => "Linux (Wayland)",
            Self::XWayland => "Linux (Wayland, window via XWayland)",
            Self::UnknownLinux => "Linux (unknown display server)",
        }
    }
}

/// Feature status reported in Settings → Platform Status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Available,
    Limited(&'static str),
    Unavailable(&'static str),
}

#[derive(Debug, Clone)]
pub struct Capabilities {
    pub session: Session,
    pub shortcut: Status,
    pub tray: Status,
    pub popup_placement: Status,
    pub always_on_top: Status,
    pub autostart: Status,
}

impl Capabilities {
    pub fn detect(shortcut_backend_ok: bool, tray_ok: bool) -> Self {
        let session = Session::detect();
        let wayland = matches!(session, Session::Wayland | Session::XWayland);
        let shortcut = match (shortcut_backend_ok, wayland) {
            (true, false) => Status::Available,
            (true, true) => Status::Limited(concat!(
                "Wayland: the shortcut only works while an X11 (XWayland) app has focus. Bind `",
                env!("CARGO_PKG_NAME"),
                " --trigger` as a custom shortcut in your desktop settings instead."
            )),
            (false, true) => Status::Unavailable(concat!(
                "Wayland doesn't let apps register global shortcuts. Bind `",
                env!("CARGO_PKG_NAME"),
                " --trigger` as a custom shortcut in your desktop settings."
            )),
            (false, false) => Status::Unavailable("Global shortcuts couldn't be initialized in this session."),
        };
        let tray = match (tray_ok, cfg!(all(unix, not(target_os = "macos")))) {
            (true, false) => Status::Available,
            (true, true) => Status::Limited(
                "The tray icon needs a StatusNotifier/AppIndicator host (GNOME needs the AppIndicator extension). Left-click opens the menu on most Linux desktops.",
            ),
            (false, _) => Status::Unavailable("No system tray is available."),
        };
        let popup_placement = if wayland {
            Status::Limited(concat!(
                "Wayland compositors choose where windows appear; ",
                app_name!(),
                " can't place the popup on the cursor's monitor."
            ))
        } else {
            Status::Available
        };
        let always_on_top =
            if session == Session::Wayland { Status::Limited("Wayland compositors may ignore always-on-top.") } else { Status::Available };
        Self { session, shortcut, tray, popup_placement, always_on_top, autostart: autostart::status() }
    }
}

/// Show a folder in the file manager, or a text file in the default editor.
pub fn open_path(path: &Path) -> std::io::Result<()> {
    let is_dir = path.metadata()?.is_dir();
    let (program, args): (_, &[&str]) = if cfg!(windows) {
        (if is_dir { "explorer" } else { "notepad" }, &[])
    } else if cfg!(target_os = "macos") {
        ("open", if is_dir { &[] } else { &["-t"] }) // -t: nothing is registered for .toml
    } else {
        ("xdg-open", &[])
    };
    let mut child = std::process::Command::new(program).args(args).arg(path).spawn()?;
    // Reap it in the background; it may run as long as the editor stays open.
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub struct Dirs {
    pub config: PathBuf,
    pub logs: PathBuf,
    pub runtime: PathBuf,
}

impl Dirs {
    pub fn resolve() -> Option<Self> {
        let p = directories::ProjectDirs::from(crate::brand::QUALIFIER, crate::brand::ORG, crate::brand::NAME)?;
        Some(Self {
            config: p.config_dir().to_path_buf(),
            logs: p.data_local_dir().join("logs"),
            runtime: p.runtime_dir().unwrap_or(p.data_local_dir()).to_path_buf(),
        })
    }
}
