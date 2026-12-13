//! Single-instance lock + local IPC (Unix domain socket / Windows named pipe). No network.
//!
//! The lock is an OS advisory file lock, released by the kernel if the process crashes,
//! so a stale lock file never blocks the next launch. The holder of the lock removes any
//! stale socket file before listening.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};

/// What a second launch asks the running instance to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// Show the popup in its idle state (does not read the clipboard).
    Open,
    /// Same as pressing the global shortcut (reads the clipboard once).
    Trigger,
    /// Open the Settings window.
    Settings,
}

impl Message {
    fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Open => b"open",
            Self::Trigger => b"trigger",
            Self::Settings => b"settings",
        }
    }
    fn parse(b: &[u8]) -> Option<Self> {
        match b {
            b"open" => Some(Self::Open),
            b"trigger" => Some(Self::Trigger),
            b"settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceError {
    Dir,
    Lock,
    Listen,
    /// Another instance holds the lock but did not accept our message.
    Unreachable,
}

impl InstanceError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Dir => "instance_dir",
            Self::Lock => "instance_lock",
            Self::Listen => "instance_listen",
            Self::Unreachable => "instance_unreachable",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Dir => "its private runtime folder could not be created.",
            Self::Lock => "the single-instance lock could not be taken.",
            Self::Listen => "it could not listen for messages from later launches.",
            Self::Unreachable => {
                concat!(
                    "another ",
                    app_name!(),
                    " is running but is not responding. Quit it (or end it in your task manager) and try again."
                )
            }
        }
    }
}

/// Held by the primary instance for its lifetime.
pub struct PrimaryGuard {
    _lock: File,
    socket_path: Option<PathBuf>,
}

impl Drop for PrimaryGuard {
    fn drop(&mut self) {
        if let Some(p) = &self.socket_path {
            let _ = fs::remove_file(p);
        }
    }
}

pub enum Acquired {
    Primary(PrimaryGuard),
    /// Another instance was running and received the message.
    Delivered,
}

fn socket_name(dir: &Path) -> io::Result<(Name<'static>, Option<PathBuf>)> {
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        // Named pipes live in a machine-wide namespace; scope the name per user and dir.
        let user = std::env::var("USERNAME").unwrap_or_default();
        let tag: u32 = dir.to_string_lossy().bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
        let name = format!("{}-{user}-{tag:08x}", crate::brand::BIN).to_ns_name::<GenericNamespaced>()?.into_owned();
        Ok((name, None))
    }
    #[cfg(not(windows))]
    {
        use interprocess::local_socket::GenericFilePath;
        // macOS allows 104 bytes for the whole path, and the folder already uses most of them.
        let file = if cfg!(target_os = "macos") { "s" } else { concat!(env!("CARGO_PKG_NAME"), ".sock") };
        let path = dir.join(file);
        let name = path.clone().to_fs_name::<GenericFilePath>()?.into_owned();
        Ok((name, Some(path)))
    }
}

/// Become the primary instance (and start listening), or deliver `msg` to the existing one.
pub fn acquire(dir: &Path, msg: Message, on_message: impl Fn(Message) + Send + Sync + 'static) -> Result<Acquired, InstanceError> {
    create_private_dir(dir).map_err(|_| InstanceError::Dir)?;
    let lock =
        OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).map_err(|_| InstanceError::Lock)?;
    let (name, socket_path) = socket_name(dir).map_err(|_| InstanceError::Listen)?;

    match lock.try_lock() {
        Ok(()) => {
            if let Some(p) = &socket_path {
                let _ = fs::remove_file(p); // stale after a crash; we own the lock
            }
            let listener = ListenerOptions::new().name(name).create_sync().map_err(|_| InstanceError::Listen)?;
            thread::Builder::new()
                .name("instance-ipc".into())
                .spawn(move || {
                    thread::scope(|scope| {
                        for conn in listener.incoming() {
                            let Ok(conn) = conn else { continue };
                            // One thread each: a client that sends nothing must not block the others,
                            // and Windows pipes have no read timeout.
                            let _ = thread::Builder::new().spawn_scoped(scope, || {
                                let mut buf = Vec::new();
                                if conn.take(16).read_to_end(&mut buf).is_ok()
                                    && let Some(m) = Message::parse(&buf)
                                {
                                    on_message(m);
                                }
                            });
                        }
                    })
                })
                .map_err(|_| InstanceError::Listen)?;
            Ok(Acquired::Primary(PrimaryGuard { _lock: lock, socket_path }))
        }
        Err(fs::TryLockError::WouldBlock) => {
            // The primary may still be starting up; retry briefly.
            for _ in 0..20 {
                if let Ok(mut s) = Stream::connect(name.borrow())
                    && s.write_all(msg.as_bytes()).is_ok()
                {
                    return Ok(Acquired::Delivered);
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(InstanceError::Unreachable)
        }
        Err(fs::TryLockError::Error(_)) => Err(InstanceError::Lock),
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn second_instance_signals_first_and_stale_state_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let primary = match acquire(dir.path(), Message::Open, move |m| tx.send(m).unwrap()).unwrap() {
            Acquired::Primary(g) => g,
            Acquired::Delivered => panic!("expected primary"),
        };
        assert!(matches!(acquire(dir.path(), Message::Trigger, |_| {}).unwrap(), Acquired::Delivered));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Trigger);
        assert!(matches!(acquire(dir.path(), Message::Settings, |_| {}).unwrap(), Acquired::Delivered));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Settings);

        // Simulate a crash: the OS releases the lock, but a stale socket file remains.
        // Unix only: a Windows named pipe has no file and closes when the process dies, which
        // can't be simulated in-process (the listener thread keeps the pipe open).
        #[cfg(unix)]
        {
            let sock = primary.socket_path.clone().unwrap();
            drop(primary);
            std::fs::write(&sock, b"stale").unwrap();
            assert!(matches!(acquire(dir.path(), Message::Open, |_| {}).unwrap(), Acquired::Primary(_)));
        }
        #[cfg(windows)]
        drop(primary);
    }

    /// The real folder on this system, with the longest user name that fits (36 bytes).
    #[cfg(target_os = "macos")]
    #[test]
    fn socket_path_fits_with_a_long_user_name() {
        let runtime = crate::platform::Dirs::resolve().unwrap().runtime;
        let home = directories::BaseDirs::new().unwrap().home_dir().to_path_buf();
        let dir = Path::new("/Users").join("u".repeat(36)).join(runtime.strip_prefix(home).unwrap());
        let path = socket_name(&dir).unwrap().1.unwrap();
        assert!(path.as_os_str().len() < 104, "{} bytes: {}", path.as_os_str().len(), path.display());
    }

    #[cfg(unix)]
    #[test]
    fn runtime_folder_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let _guard = acquire(dir.path(), Message::Open, |_| {}).unwrap();
        assert_eq!(fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn silent_connection_does_not_block_later_launches() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let _guard = acquire(dir.path(), Message::Open, move |m| tx.send(m).unwrap()).unwrap();
        let _silent = Stream::connect(socket_name(dir.path()).unwrap().0).unwrap();
        assert!(matches!(acquire(dir.path(), Message::Trigger, |_| {}).unwrap(), Acquired::Delivered));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Trigger);
    }

    #[test]
    fn garbage_messages_ignored() {
        for m in [Message::Open, Message::Trigger, Message::Settings] {
            assert_eq!(Message::parse(m.as_bytes()), Some(m));
        }
        assert_eq!(Message::parse(b"https://x"), None);
        assert_eq!(Message::parse(b"open"), Some(Message::Open));
    }
}
