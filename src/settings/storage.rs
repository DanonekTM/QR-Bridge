//! Atomic, recoverable config file storage.
//!
//! Layout in the config dir:
//! - `config.toml`          primary
//! - `config.toml.bak`      last-known-good copy
//! - `config.toml.damaged-<unix>`  preserved unreadable files
//! - `config.toml.tmp`      in-flight write (renamed over the primary)

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{DecodeError, Settings, decode, encode};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    pub first_run: bool,
    /// Primary could not be used and was renamed to this file.
    pub damaged_preserved: Option<PathBuf>,
    pub recovered_from_backup: bool,
    pub used_defaults_after_failure: bool,
    pub replaced_fields: Vec<&'static str>,
    pub migrated_from: Option<i64>,
}

impl LoadReport {
    /// Human summary for Settings → Diagnostics, or `None` if nothing notable happened.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(p) = &self.damaged_preserved {
            parts.push(format!("The settings file was unreadable and was kept as {} for diagnosis.", p.display()));
        }
        if self.recovered_from_backup {
            parts.push("Settings were restored from the last known-good backup.".into());
        }
        if self.used_defaults_after_failure {
            parts.push("No valid backup was available, so default settings are in use.".into());
        }
        if !self.replaced_fields.is_empty() {
            parts.push(format!("Invalid values were reset to defaults: {}.", self.replaced_fields.join(", ")));
        }
        if let Some(v) = self.migrated_from {
            parts.push(format!("Settings were upgraded from schema version {v}."));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

#[derive(Debug)]
pub enum WriteError {
    CreateDir,
    WriteTemp,
    Flush,
    Replace,
}

impl WriteError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::CreateDir => "config_create_dir",
            Self::WriteTemp => "config_write_temp",
            Self::Flush => "config_flush",
            Self::Replace => "config_replace",
        }
    }
    pub fn message(&self) -> &'static str {
        match self {
            Self::CreateDir => "Couldn't create the settings folder. Your changes were not saved.",
            Self::WriteTemp | Self::Flush => "Couldn't write the settings file (disk full or no permission?). Your changes were not saved.",
            Self::Replace => "Couldn't replace the settings file. The previous settings are unchanged.",
        }
    }
}

pub struct Store {
    dir: PathBuf,
    /// Original TOML table, to preserve unknown fields on save.
    table: toml::Table,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, table: toml::Table::new() }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("config.toml")
    }
    fn backup_path(&self) -> PathBuf {
        self.dir.join("config.toml.bak")
    }

    pub fn load(&mut self) -> (Settings, LoadReport) {
        let mut report = LoadReport::default();
        let primary = self.path();
        let text = match fs::read_to_string(&primary) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                report.first_run = true;
                return (Settings::default(), report);
            }
            Err(_) => String::from("\u{0}unreadable"), // treat I/O or bad UTF-8 as damage
        };
        match parse(&text) {
            Ok(d) => {
                report.replaced_fields = d.replaced;
                report.migrated_from = d.migrated_from;
                self.table = d.table;
                if report.replaced_fields.is_empty() {
                    // Fully valid primary becomes the last-known-good backup.
                    let _ = atomic_write(&self.backup_path(), text.as_bytes());
                }
                (d.settings, report)
            }
            Err(_) => {
                let damaged = self.dir.join(format!("config.toml.damaged-{}", unix_now()));
                if fs::rename(&primary, &damaged).is_ok() {
                    report.damaged_preserved = Some(damaged);
                }
                let backup = fs::read_to_string(self.backup_path()).ok().and_then(|t| parse(&t).ok());
                let settings = match backup {
                    Some(d) => {
                        report.recovered_from_backup = true;
                        self.table = d.table;
                        d.settings
                    }
                    None => {
                        report.used_defaults_after_failure = true;
                        Settings::default()
                    }
                };
                // Put a usable primary back in place.
                let _ = self.save(&settings);
                (settings, report)
            }
        }
    }

    /// Atomically write settings, then refresh the last-known-good backup.
    pub fn save(&mut self, s: &Settings) -> Result<(), WriteError> {
        fs::create_dir_all(&self.dir).map_err(|_| WriteError::CreateDir)?;
        let text = encode(s, &self.table);
        atomic_write(&self.path(), text.as_bytes())?;
        let _ = atomic_write(&self.backup_path(), text.as_bytes());
        self.table = text.parse().unwrap_or_default();
        Ok(())
    }
}

fn parse(text: &str) -> Result<super::Decoded, DecodeError> {
    let table: toml::Table = text.parse().map_err(|_| DecodeError::UnsupportedSchema)?;
    decode(table)
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Write to a temp file in the same directory, fsync, then rename over the target.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    let tmp = target.with_extension("toml.tmp");
    let result = (|| {
        let _ = fs::remove_file(&tmp); // a leftover temp file would keep its old permissions
        let mut f = crate::diagnostics::private_file(fs::OpenOptions::new().write(true).create_new(true))
            .open(&tmp)
            .map_err(|_| WriteError::WriteTemp)?;
        f.write_all(bytes).map_err(|_| WriteError::WriteTemp)?;
        f.sync_all().map_err(|_| WriteError::Flush)?;
        drop(f);
        fs::rename(&tmp, target).map_err(|_| WriteError::Replace)?;
        #[cfg(unix)]
        if let Some(dir) = target.parent() {
            // Persist the rename itself.
            let _ = fs::File::open(dir).and_then(|d| d.sync_all());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn written_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("config.toml");
        fs::write(target.with_extension("toml.tmp"), "stale").unwrap(); // leftover from a crash
        atomic_write(&target, b"x = 1").unwrap();
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read(&target).unwrap(), b"x = 1");
    }

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path().to_path_buf());
        (d, s)
    }

    #[test]
    fn first_run_then_roundtrip() {
        let (_d, mut st) = store();
        let (s, r) = st.load();
        assert!(r.first_run);
        assert_eq!(s, Settings::default());
        let mut s2 = s.clone();
        s2.debug_logging = true;
        st.save(&s2).unwrap();
        let (s3, r3) = Store::new(_d.path().into()).load();
        assert_eq!(s3, s2);
        assert!(r3.summary().is_none());
        assert!(st.backup_path().exists());
        assert!(!st.path().with_extension("toml.tmp").exists());
    }

    #[test]
    fn unparseable_primary_recovers_from_backup_and_is_preserved() {
        let (d, mut st) = store();
        let good = Settings { launch_at_login: true, ..Default::default() };
        st.save(&good).unwrap();
        fs::write(st.path(), "this is [[[ not toml").unwrap();

        let (s, r) = Store::new(d.path().into()).load();
        assert_eq!(s, good);
        assert!(r.recovered_from_backup);
        let damaged = r.damaged_preserved.clone().unwrap();
        assert_eq!(fs::read_to_string(damaged).unwrap(), "this is [[[ not toml");
        assert!(r.summary().unwrap().contains("backup"));
        // Primary rewritten and valid again.
        assert_eq!(Store::new(d.path().into()).load().0, good);
    }

    #[test]
    fn unparseable_without_backup_uses_defaults() {
        let (d, st) = store();
        fs::write(st.path(), [0xff, 0xfe, 0x00]).unwrap();
        let (s, r) = Store::new(d.path().into()).load();
        assert_eq!(s, Settings::default());
        assert!(r.used_defaults_after_failure);
        assert!(r.damaged_preserved.is_some());
    }

    #[test]
    fn corrupt_backup_is_not_used() {
        let (d, st) = store();
        fs::write(st.path(), "garbage = = =").unwrap();
        fs::write(st.backup_path(), "also garbage [").unwrap();
        let (s, r) = Store::new(d.path().into()).load();
        assert_eq!(s, Settings::default());
        assert!(r.used_defaults_after_failure && !r.recovered_from_backup);
    }

    #[test]
    fn invalid_field_does_not_overwrite_backup() {
        let (d, mut st) = store();
        st.save(&Settings { debug_logging: true, ..Settings::default() }).unwrap();
        let backup_before = fs::read_to_string(st.backup_path()).unwrap();
        fs::write(st.path(), "schema_version = 2\n[general]\nlaunch_at_login = 5\n").unwrap();
        let (_, r) = Store::new(d.path().into()).load();
        assert_eq!(r.replaced_fields, vec!["launch_at_login"]);
        assert_eq!(fs::read_to_string(st.backup_path()).unwrap(), backup_before);
    }

    #[test]
    fn failed_atomic_write_leaves_primary_intact() {
        let (_d, mut st) = store();
        st.save(&Settings::default()).unwrap();
        let before = fs::read_to_string(st.path()).unwrap();
        // Block the temp path with a directory so the write fails.
        fs::create_dir(st.path().with_extension("toml.tmp")).unwrap();
        let err = st.save(&Settings { launch_at_login: true, ..Settings::default() }).unwrap_err();
        assert_eq!(err.code(), "config_write_temp");
        assert_eq!(fs::read_to_string(st.path()).unwrap(), before);
    }

    #[test]
    fn never_persists_url_like_data() {
        let (_d, mut st) = store();
        st.save(&Settings::default()).unwrap();
        let text = fs::read_to_string(st.path()).unwrap();
        assert!(!text.contains("http"));
    }
}
