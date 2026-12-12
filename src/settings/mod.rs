//! Settings model, validation, migration, and crash-safe TOML storage.

mod storage;
pub use storage::{LoadReport, Store, WriteError};

use crate::shortcut::Shortcut;

pub const SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub launch_at_login: bool,
    pub monochrome_tray_icon: bool,
    pub shortcut: String,
    pub debug_logging: bool,
    pub first_run_done: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            // Linux can't tell us the panel colour, and the white icon is hard to see on a light one.
            monochrome_tray_icon: cfg!(any(windows, target_os = "macos")),
            shortcut: Shortcut::platform_default().to_string(),
            debug_logging: false,
            first_run_done: false,
        }
    }
}

/// Outcome of interpreting a parsed TOML table.
#[derive(Debug)]
pub struct Decoded {
    pub settings: Settings,
    /// Field names that were invalid and replaced by defaults.
    pub replaced: Vec<&'static str>,
    pub migrated_from: Option<i64>,
    /// The original table, kept so unknown fields survive a save.
    pub table: toml::Table,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Schema newer than we understand or not a version at all.
    UnsupportedSchema,
}

/// Interpret a TOML table: migrate older schemas, validate each field, default invalid ones.
pub fn decode(mut table: toml::Table) -> Result<Decoded, DecodeError> {
    let version = match table.get("schema_version") {
        None => 1, // v1 files had no version key
        Some(toml::Value::Integer(v)) => *v,
        Some(_) => return Err(DecodeError::UnsupportedSchema),
    };
    let migrated_from = match version {
        1 => {
            migrate_v1(&mut table);
            Some(1)
        }
        SCHEMA_VERSION => None,
        _ => return Err(DecodeError::UnsupportedSchema),
    };

    let d = Settings::default();
    let mut replaced = Vec::new();
    let mut get_bool = |section: &str, key: &'static str, default: bool| -> bool {
        match table.get(section).and_then(|s| s.get(key)) {
            None => default,
            Some(toml::Value::Boolean(b)) => *b,
            Some(_) => {
                replaced.push(key);
                default
            }
        }
    };
    let launch_at_login = get_bool("general", "launch_at_login", d.launch_at_login);
    let monochrome_tray_icon = get_bool("general", "monochrome_tray_icon", d.monochrome_tray_icon);
    let first_run_done = get_bool("general", "first_run_done", d.first_run_done);
    let debug_logging = get_bool("diagnostics", "debug_logging", d.debug_logging);
    let shortcut = match table.get("shortcut").and_then(|s| s.get("accelerator")) {
        None => d.shortcut.clone(),
        Some(toml::Value::String(s)) if Shortcut::parse(s).and_then(|k| k.validate()).is_ok() => s.clone(),
        Some(_) => {
            replaced.push("accelerator");
            d.shortcut.clone()
        }
    };
    Ok(Decoded {
        settings: Settings { launch_at_login, monochrome_tray_icon, shortcut, debug_logging, first_run_done },
        replaced,
        migrated_from,
        table,
    })
}

/// v1 (pre-release layout): flat `hotkey`, `autostart`, `debug` keys.
fn migrate_v1(t: &mut toml::Table) {
    let mut general = toml::Table::new();
    let mut shortcut = toml::Table::new();
    let mut diagnostics = toml::Table::new();
    if let Some(v) = t.remove("autostart") {
        general.insert("launch_at_login".into(), v);
    }
    if let Some(v) = t.remove("hotkey") {
        shortcut.insert("accelerator".into(), v);
    }
    if let Some(v) = t.remove("debug") {
        diagnostics.insert("debug_logging".into(), v);
    }
    t.insert("general".into(), general.into());
    t.insert("shortcut".into(), shortcut.into());
    t.insert("diagnostics".into(), diagnostics.into());
    t.insert("schema_version".into(), SCHEMA_VERSION.into());
}

/// Merge settings into the preserved table (unknown keys untouched) and serialize.
pub fn encode(s: &Settings, preserved: &toml::Table) -> String {
    let mut t = preserved.clone();
    t.insert("schema_version".into(), SCHEMA_VERSION.into());
    let mut set = |section: &str, key: &str, v: toml::Value| {
        let entry = t.entry(section.to_string()).or_insert_with(|| toml::Table::new().into());
        if !entry.is_table() {
            *entry = toml::Table::new().into();
        }
        entry.as_table_mut().unwrap().insert(key.into(), v);
    };
    set("general", "launch_at_login", s.launch_at_login.into());
    set("general", "monochrome_tray_icon", s.monochrome_tray_icon.into());
    set("general", "first_run_done", s.first_run_done.into());
    set("shortcut", "accelerator", s.shortcut.clone().into());
    set("diagnostics", "debug_logging", s.debug_logging.into());
    // Nothing URL-related is ever part of Settings, so nothing URL-related can be written.
    toml::to_string_pretty(&t).expect("toml table serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> toml::Table {
        s.parse().unwrap()
    }

    #[test]
    fn roundtrip_preserves_unknown_fields() {
        let src = "schema_version = 2\nfuture_flag = 7\n[general]\nlaunch_at_login = true\nnew_thing = \"x\"\n[extra]\na = 1\n";
        let d = decode(parse(src)).unwrap();
        assert!(d.settings.launch_at_login);
        let out = encode(&d.settings, &d.table);
        let back = parse(&out);
        assert_eq!(back["future_flag"].as_integer(), Some(7));
        assert_eq!(back["general"]["new_thing"].as_str(), Some("x"));
        assert_eq!(back["extra"]["a"].as_integer(), Some(1));
        assert_eq!(decode(back).unwrap().settings, d.settings);
    }

    #[test]
    fn tray_icon_choice_is_kept() {
        let default = Settings::default();
        assert_eq!(decode(parse("schema_version = 2\n")).unwrap().settings, default, "older files get the default");
        let s = Settings { monochrome_tray_icon: !default.monochrome_tray_icon, ..default };
        assert_eq!(decode(parse(&encode(&s, &toml::Table::new()))).unwrap().settings, s);
    }

    #[test]
    fn invalid_fields_default_individually() {
        let src = "schema_version = 2\n[general]\nlaunch_at_login = \"yes\"\n[shortcut]\naccelerator = \"Q\"\n[diagnostics]\ndebug_logging = true\n";
        let d = decode(parse(src)).unwrap();
        assert!(!d.settings.launch_at_login);
        assert_eq!(d.settings.shortcut, Settings::default().shortcut);
        assert!(d.settings.debug_logging, "valid field kept");
        assert_eq!(d.replaced, vec!["launch_at_login", "accelerator"]);
    }

    #[test]
    fn migrates_v1() {
        let d = decode(parse("hotkey = \"Ctrl+Shift+K\"\nautostart = true\ndebug = false\nkeepme = 1\n")).unwrap();
        assert_eq!(d.migrated_from, Some(1));
        assert_eq!(d.settings.shortcut, "Ctrl+Shift+K");
        assert!(d.settings.launch_at_login);
        assert_eq!(d.table["keepme"].as_integer(), Some(1));
        assert!(d.table.get("hotkey").is_none());
    }

    #[test]
    fn rejects_future_schema() {
        assert_eq!(decode(parse("schema_version = 99\n")).unwrap_err(), DecodeError::UnsupportedSchema);
        assert_eq!(decode(parse("schema_version = \"2\"\n")).unwrap_err(), DecodeError::UnsupportedSchema);
    }
}
