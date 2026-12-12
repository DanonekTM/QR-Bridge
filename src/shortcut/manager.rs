//! OS registration. Keeps the last working shortcut when a new one fails.

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};

use super::Shortcut;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterError {
    /// The global shortcut service is unavailable (e.g. Wayland without X11).
    Unsupported,
    /// Another application already owns the combination.
    Conflict,
    /// The OS refused for another reason.
    Failed,
}

impl RegisterError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "shortcut_unsupported",
            Self::Conflict => "shortcut_conflict",
            Self::Failed => "shortcut_failed",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "Global shortcuts aren't available in this session.",
            Self::Conflict => "That shortcut is already used by another application.",
            Self::Failed => "The operating system refused to register that shortcut.",
        }
    }
}

pub struct ShortcutManager {
    manager: Option<GlobalHotKeyManager>,
    active: Option<HotKey>,
    active_shortcut: Option<Shortcut>,
}

impl ShortcutManager {
    /// Must run on the main/event-loop thread (macOS, Windows requirement).
    pub fn new() -> Self {
        // On Linux global-hotkey uses X11 from a background thread and reports success even
        // when there is no X server (pure Wayland), so check for one first.
        let x11 = !cfg!(target_os = "linux") || std::env::var_os("DISPLAY").is_some();
        Self { manager: if x11 { GlobalHotKeyManager::new().ok() } else { None }, active: None, active_shortcut: None }
    }

    /// Like a session without shortcut support, so tests never grab a real shortcut.
    #[cfg(test)]
    pub(crate) fn without_backend() -> Self {
        Self { manager: None, active: None, active_shortcut: None }
    }

    pub fn available(&self) -> bool {
        self.manager.is_some()
    }

    pub fn active(&self) -> Option<Shortcut> {
        self.active_shortcut
    }

    /// Install a handler called on every shortcut press (from a backend thread).
    pub fn set_handler(f: impl Fn() + Send + Sync + 'static) {
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed {
                f();
            }
        }));
    }

    fn register_raw(&self, hk: HotKey) -> Result<(), RegisterError> {
        let m = self.manager.as_ref().ok_or(RegisterError::Unsupported)?;
        m.register(hk).map_err(|e| match e {
            global_hotkey::Error::AlreadyRegistered(_) => RegisterError::Conflict,
            _ => RegisterError::Failed,
        })
    }

    /// Switch to `new`. On failure the previous shortcut is registered again; `active()` is
    /// `None` if even that failed.
    pub fn activate(&mut self, new: Shortcut) -> Result<(), RegisterError> {
        let hk = new.to_hotkey();
        if self.active == Some(hk) {
            return Ok(());
        }
        let old = self.active.take();
        if let (Some(m), Some(o)) = (&self.manager, old) {
            let _ = m.unregister(o);
        }
        match self.register_raw(hk) {
            Ok(()) => {
                self.active = Some(hk);
                self.active_shortcut = Some(new);
                Ok(())
            }
            Err(e) => {
                if let Some(o) = old
                    && self.register_raw(o).is_ok()
                {
                    self.active = Some(o);
                } else {
                    self.active_shortcut = None;
                }
                Err(e)
            }
        }
    }

    /// Check a candidate can be registered, without changing the active shortcut.
    pub fn test(&self, candidate: Shortcut) -> Result<(), RegisterError> {
        let hk = candidate.to_hotkey();
        if self.active == Some(hk) {
            return Ok(());
        }
        self.register_raw(hk)?;
        if let Some(m) = &self.manager {
            let _ = m.unregister(hk);
        }
        Ok(())
    }

    pub fn unregister_all(&mut self) {
        if let (Some(m), Some(hk)) = (&self.manager, self.active.take()) {
            let _ = m.unregister(hk);
        }
        self.active_shortcut = None;
    }
}

impl Default for ShortcutManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_shortcut_support_nothing_becomes_active() {
        let mut m = ShortcutManager::without_backend();
        let sc = Shortcut::parse(&crate::settings::Settings::default().shortcut).unwrap();
        assert!(!m.available());
        assert_eq!(m.test(sc), Err(RegisterError::Unsupported));
        assert_eq!(m.activate(sc), Err(RegisterError::Unsupported));
        assert_eq!(m.active(), None);
    }
}
