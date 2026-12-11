//! Global shortcut model, validation, recording conversion, and registration.

mod manager;
pub use manager::{RegisterError, ShortcutManager};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd on macOS, Windows/Super key elsewhere.
    pub meta: bool,
    pub key: Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutError {
    Unparseable,
    NoModifier,
    ShiftOnly,
    UnsupportedKey,
    ReservedBySystem,
}

impl ShortcutError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unparseable => "That isn't a recognizable shortcut.",
            Self::NoModifier => "Use at least one modifier: Ctrl, Alt, or the Windows/Command key.",
            Self::ShiftOnly => "Shift alone isn't enough; add Ctrl, Alt, or the Windows/Command key.",
            Self::UnsupportedKey => "That key can't be used for a global shortcut. Use a letter, digit, or F-key.",
            Self::ReservedBySystem => "That shortcut is reserved by the operating system.",
        }
    }
}

const KEYS: &[(Code, &str)] = &[
    (Code::KeyA, "A"),
    (Code::KeyB, "B"),
    (Code::KeyC, "C"),
    (Code::KeyD, "D"),
    (Code::KeyE, "E"),
    (Code::KeyF, "F"),
    (Code::KeyG, "G"),
    (Code::KeyH, "H"),
    (Code::KeyI, "I"),
    (Code::KeyJ, "J"),
    (Code::KeyK, "K"),
    (Code::KeyL, "L"),
    (Code::KeyM, "M"),
    (Code::KeyN, "N"),
    (Code::KeyO, "O"),
    (Code::KeyP, "P"),
    (Code::KeyQ, "Q"),
    (Code::KeyR, "R"),
    (Code::KeyS, "S"),
    (Code::KeyT, "T"),
    (Code::KeyU, "U"),
    (Code::KeyV, "V"),
    (Code::KeyW, "W"),
    (Code::KeyX, "X"),
    (Code::KeyY, "Y"),
    (Code::KeyZ, "Z"),
    (Code::Digit0, "0"),
    (Code::Digit1, "1"),
    (Code::Digit2, "2"),
    (Code::Digit3, "3"),
    (Code::Digit4, "4"),
    (Code::Digit5, "5"),
    (Code::Digit6, "6"),
    (Code::Digit7, "7"),
    (Code::Digit8, "8"),
    (Code::Digit9, "9"),
    (Code::F1, "F1"),
    (Code::F2, "F2"),
    (Code::F3, "F3"),
    (Code::F4, "F4"),
    (Code::F5, "F5"),
    (Code::F6, "F6"),
    (Code::F7, "F7"),
    (Code::F8, "F8"),
    (Code::F9, "F9"),
    (Code::F10, "F10"),
    (Code::F11, "F11"),
    (Code::F12, "F12"),
    (Code::Space, "Space"),
];

impl Shortcut {
    pub fn platform_default() -> Self {
        // Ctrl+Alt+Q everywhere; on macOS that is Control+Option+Q, which avoids Cmd+Q (Quit).
        Self { ctrl: true, alt: true, shift: false, meta: false, key: Code::KeyQ }
    }

    /// Parse "Ctrl+Alt+Q" style strings (case-insensitive; "Cmd"/"Super"/"Win" = meta, "Option" = alt).
    pub fn parse(s: &str) -> Result<Self, ShortcutError> {
        let mut sc = Self { ctrl: false, alt: false, shift: false, meta: false, key: Code::Unidentified };
        let mut key = None;
        for tok in s.split('+').map(str::trim) {
            if key.is_some() {
                return Err(ShortcutError::Unparseable); // modifiers must precede the key
            }
            match tok.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => sc.ctrl = true,
                "alt" | "option" => sc.alt = true,
                "shift" => sc.shift = true,
                "cmd" | "command" | "super" | "win" | "meta" => sc.meta = true,
                other => {
                    key = Some(KEYS.iter().find(|(_, n)| n.eq_ignore_ascii_case(other)).map(|(c, _)| *c).ok_or(ShortcutError::Unparseable)?)
                }
            }
        }
        sc.key = key.ok_or(ShortcutError::Unparseable)?;
        Ok(sc)
    }

    /// Reject combinations that are unusable or would shadow OS shortcuts.
    pub fn validate(self) -> Result<Self, ShortcutError> {
        if !(self.ctrl || self.alt || self.meta) {
            return Err(if self.shift { ShortcutError::ShiftOnly } else { ShortcutError::NoModifier });
        }
        if !KEYS.iter().any(|(c, _)| *c == self.key) {
            return Err(ShortcutError::UnsupportedKey);
        }
        let only = |ctrl, alt, shift, meta| (self.ctrl, self.alt, self.shift, self.meta) == (ctrl, alt, shift, meta);
        let reserved = match self.key {
            // Alt+F4 close window, Cmd+Q quit, Cmd+Space Spotlight, Cmd+Tab etc.
            Code::F4 => only(false, true, false, false),
            Code::KeyQ | Code::KeyW | Code::KeyH | Code::KeyM => only(false, false, false, true),
            Code::Space => only(false, false, false, true) || only(true, false, false, false),
            Code::KeyL => only(false, false, false, true) || only(true, false, false, true), // Win+L / Super+L lock the screen; Ctrl+Cmd+L is a common macOS lock binding
            Code::KeyC | Code::KeyV | Code::KeyX | Code::KeyZ | Code::KeyA => {
                only(true, false, false, false) || only(false, false, false, true)
            }
            _ => false,
        };
        if reserved || (self.key == Code::KeyQ && self.ctrl && self.meta && !self.alt) {
            return Err(ShortcutError::ReservedBySystem);
        }
        Ok(self)
    }

    pub fn to_hotkey(self) -> HotKey {
        let mut m = Modifiers::empty();
        m.set(Modifiers::CONTROL, self.ctrl);
        m.set(Modifiers::ALT, self.alt);
        m.set(Modifiers::SHIFT, self.shift);
        m.set(Modifiers::META, self.meta);
        HotKey::new(Some(m), self.key)
    }

    /// Build from a key press captured by the press-to-record editor.
    pub fn from_egui(key: eframe::egui::Key, m: eframe::egui::Modifiers) -> Option<Self> {
        use eframe::egui::Key as K;
        let name = key.name();
        let code = KEYS.iter().find(|(_, n)| *n == name).map(|(c, _)| *c).or(match key {
            K::Space => Some(Code::Space),
            _ => None,
        })?;
        // egui reports Cmd as `mac_cmd` on macOS; `command` aliases ctrl elsewhere.
        let meta = if cfg!(target_os = "macos") { m.mac_cmd } else { false };
        Some(Self { ctrl: m.ctrl, alt: m.alt, shift: m.shift, meta, key: code })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mac = cfg!(target_os = "macos");
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push(if mac { "Option" } else { "Alt" });
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.meta {
            parts.push(if mac { "Cmd" } else { "Super" });
        }
        let key = KEYS.iter().find(|(c, _)| *c == self.key).map(|(_, n)| *n).unwrap_or("?");
        parts.push(key);
        f.write_str(&parts.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_display_roundtrip() {
        let s = Shortcut::parse("ctrl + alt + q").unwrap();
        assert_eq!(s, Shortcut::platform_default());
        assert_eq!(Shortcut::parse(&s.to_string()).unwrap(), s);
        assert_eq!(Shortcut::parse("Cmd+Shift+F5").unwrap().key, Code::F5);
        assert!(Shortcut::parse("Ctrl+Q+Alt").is_err());
        assert!(Shortcut::parse("Ctrl+Escape").is_err());
        assert!(Shortcut::parse("").is_err());
    }

    #[test]
    fn validation() {
        use ShortcutError::*;
        let v = |s: &str| Shortcut::parse(s).unwrap().validate().map(|_| ());
        assert_eq!(v("Ctrl+Alt+Q"), Ok(()));
        assert_eq!(v("Q"), Err(NoModifier));
        assert_eq!(v("Shift+Q"), Err(ShiftOnly));
        assert_eq!(v("Alt+F4"), Err(ReservedBySystem));
        assert_eq!(v("Cmd+Q"), Err(ReservedBySystem));
        assert_eq!(v("Ctrl+C"), Err(ReservedBySystem));
        assert_eq!(v("Super+L"), Err(ReservedBySystem));
        assert_eq!(v("Ctrl+Shift+C"), Ok(()));
    }

    #[test]
    fn default_is_valid() {
        assert!(Shortcut::platform_default().validate().is_ok());
    }

    #[test]
    fn records_from_egui() {
        let m = eframe::egui::Modifiers { ctrl: true, alt: true, ..Default::default() };
        let s = Shortcut::from_egui(eframe::egui::Key::K, m).unwrap();
        assert_eq!(s.to_string(), if cfg!(target_os = "macos") { "Ctrl+Option+K" } else { "Ctrl+Alt+K" });
        assert!(Shortcut::from_egui(eframe::egui::Key::Escape, m).is_none());
    }
}
