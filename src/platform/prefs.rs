//! OS accessibility preferences: high contrast and reduced motion. Read once at startup
//! and when a window is (re)opened. Unknown means "not requested".

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct A11yPrefs {
    pub high_contrast: bool,
    pub reduce_motion: bool,
}

pub fn detect() -> A11yPrefs {
    imp::detect()
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::A11yPrefs;
    use std::process::Command;

    fn gsettings(schema: &str, key: &str) -> Option<String> {
        let out = Command::new("gsettings").args(["get", schema, key]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    pub fn detect() -> A11yPrefs {
        let theme = gsettings("org.gnome.desktop.interface", "gtk-theme").unwrap_or_default();
        A11yPrefs {
            high_contrast: gsettings("org.gnome.desktop.a11y.interface", "high-contrast").as_deref() == Some("true")
                || theme.to_ascii_lowercase().contains("highcontrast"),
            reduce_motion: gsettings("org.gnome.desktop.interface", "enable-animations").as_deref() == Some("false"),
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::A11yPrefs;
    use objc2_app_kit::NSWorkspace;

    pub fn detect() -> A11yPrefs {
        let ws = NSWorkspace::sharedWorkspace();
        A11yPrefs {
            high_contrast: ws.accessibilityDisplayShouldIncreaseContrast(),
            reduce_motion: ws.accessibilityDisplayShouldReduceMotion(),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::A11yPrefs;
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW};

    pub fn detect() -> A11yPrefs {
        unsafe {
            let mut hc: HIGHCONTRASTW = std::mem::zeroed();
            hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
            let high_contrast = SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&mut hc as *mut HIGHCONTRASTW).cast(), 0) != 0
                && hc.dwFlags & HCF_HIGHCONTRASTON != 0;
            let mut anim: i32 = 1;
            let ok = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut anim as *mut i32).cast(), 0) != 0;
            A11yPrefs { high_contrast, reduce_motion: ok && anim == 0 }
        }
    }
}
