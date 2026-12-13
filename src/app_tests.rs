//! Drives the real popup and Settings UI without a window: a fake clipboard, a temporary
//! settings folder, and buttons found by the label a screen reader would announce.

use super::*;
use crate::clipboard::ClipboardError;
use crate::platform::autostart;
use eframe::App as _;
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};
use egui::{Event, Key, Modifiers};
use std::sync::Mutex;

const LINK: &str = "https://secret.example/token-abc";
const QR_LABEL: &str = "QR code for the copied link";

struct Harness {
    app: App,
    ctx: egui::Context,
    frame: eframe::Frame,
    clipboard: Arc<Mutex<Result<String, ClipboardError>>>,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (sender, events) = std::sync::mpsc::channel();
        let clipboard = Arc::new(Mutex::new(Ok(LINK.to_string())));
        let source = clipboard.clone();
        let app = App {
            events,
            sender,
            waker: Waker::default(),
            worker: QrWorker::spawn(Box::new(move || source.lock().unwrap().clone()), Box::new(|| {})),
            popup: PopupState::Hidden,
            placement: None,
            focus_pending: false,
            front: Mode::Popup,
            shown: None,
            settings_open: false,
            // Same as the real entry, so Save never touches this computer's launch-at-login.
            settings: Settings { launch_at_login: autostart::is_enabled(), ..Settings::default() },
            draft: None,
            store: Store::new(dir.path().to_path_buf()),
            shortcuts: ShortcutManager::without_backend(),
            tray: None,
            caps: Capabilities::detect(false, false),
            prefs: A11yPrefs { high_contrast: false, reduce_motion: true },
            load_summary: None,
            shortcut_warning: None,
            update: UpdateUi::Idle,
            dirs: Dirs { config: dir.path().into(), logs: dir.path().into(), runtime: dir.path().into() },
            fatal: None,
            quitting: false,
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Self { app, ctx, frame: eframe::Frame::_new_kittest(), clipboard, dir }
    }

    /// Draw one frame; returns the id and text of everything a screen reader can see.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(NodeId, String)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, crate::settings_window::SIZE);
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let (app, frame) = (&mut self.app, &mut self.frame);
        app.logic(&self.ctx, frame);
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, frame));
        out.textures_delta.clear(); // nothing is painted here
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        nodes.into_iter().filter_map(|(id, n)| Some((id, n.label().or(n.value())?.to_string()))).collect()
    }

    fn send(&mut self, ev: AppEvent) {
        self.app.sender.send(ev).unwrap();
        self.frame(vec![]);
    }

    fn shows(&mut self, text: &str) -> bool {
        self.frame(vec![]).iter().any(|(_, l)| l.contains(text))
    }

    fn click(&mut self, label: &str) {
        let nodes = self.frame(vec![]);
        let target_node = nodes.iter().find(|(_, l)| l == label).unwrap_or_else(|| panic!("no {label:?} in {nodes:?}")).0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
    }

    /// Wait for the background worker to answer.
    fn wait_for_result(&mut self) {
        let start = std::time::Instant::now();
        while matches!(self.app.popup, PopupState::Loading { .. }) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            std::thread::sleep(Duration::from_millis(5));
            self.frame(vec![]);
        }
    }
}

#[test]
fn shortcut_shows_a_qr_code_and_never_the_link() {
    let mut h = Harness::new();
    h.send(AppEvent::Shortcut);
    h.wait_for_result();
    assert!(h.shows(QR_LABEL));
    assert!(!h.shows("secret.example"), "the link must not be visible");
    h.press(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.mode(), None, "Escape closes the popup");
}

#[test]
fn clipboard_problem_is_explained_and_retry_recovers() {
    let mut h = Harness::new();
    *h.clipboard.lock().unwrap() = Ok("no link here".into());
    h.send(AppEvent::Ipc(Message::Trigger));
    h.wait_for_result();
    assert!(h.shows(ClipboardError::NoUrl.message()));
    assert!(!h.shows(QR_LABEL));

    *h.clipboard.lock().unwrap() = Ok(LINK.into());
    h.click("Retry");
    h.wait_for_result();
    assert!(h.shows(QR_LABEL));
}

#[test]
fn open_does_not_read_the_clipboard_until_asked() {
    let mut h = Harness::new();
    h.send(AppEvent::Tray(TrayAction::Open));
    assert!(matches!(h.app.popup, PopupState::Idle { .. }));
    h.click("Read clipboard now");
    h.wait_for_result();
    assert!(h.shows(QR_LABEL));
}

#[test]
fn closing_the_popup_drops_a_late_result() {
    let mut h = Harness::new();
    let clipboard = h.clipboard.clone();
    let busy = clipboard.lock().unwrap(); // the worker waits here, like a slow clipboard
    h.send(AppEvent::Shortcut);
    h.press(Key::Escape, Modifiers::NONE);
    drop(busy);
    std::thread::sleep(Duration::from_millis(100));
    h.frame(vec![]);
    assert!(!h.app.popup.is_visible());
}

#[test]
fn newest_of_popup_and_settings_is_in_front() {
    let mut h = Harness::new();
    h.send(AppEvent::Tray(TrayAction::Settings));
    assert_eq!(h.app.mode(), Some(Mode::Settings));
    h.send(AppEvent::Shortcut);
    assert_eq!(h.app.mode(), Some(Mode::Popup));
    h.press(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.mode(), Some(Mode::Settings), "Settings comes back");
    h.click("Cancel");
    assert_eq!(h.app.mode(), None);
}

#[test]
fn settings_are_saved_on_save_and_dropped_on_cancel() {
    let mut h = Harness::new();
    let before = h.app.settings.monochrome_tray_icon;
    let other = if before { "Color" } else { "Monochrome" };

    h.send(AppEvent::Tray(TrayAction::Settings));
    h.click(other);
    h.click("Cancel");
    assert_eq!(h.app.settings.monochrome_tray_icon, before);

    h.send(AppEvent::Tray(TrayAction::Settings));
    h.click(other);
    h.click("Save");
    assert_eq!(h.app.mode(), None, "Save closes Settings");
    let (saved, _) = Store::new(h.dir.path().to_path_buf()).load();
    assert_eq!(saved.monochrome_tray_icon, !before, "written to disk");
}

#[test]
fn failed_save_keeps_settings_open_with_the_reason() {
    let mut h = Harness::new();
    let file = h.dir.path().join("a-file");
    std::fs::write(&file, "").unwrap();
    h.app.store = Store::new(file); // a file where the settings folder should be
    h.send(AppEvent::Tray(TrayAction::Settings));
    h.click("Save");
    assert_eq!(h.app.mode(), Some(Mode::Settings));
    let error = h.app.draft.as_ref().unwrap().save_error.clone().unwrap();
    assert!(h.shows(&error));
}

#[test]
fn opening_a_missing_settings_file_says_so() {
    let mut h = Harness::new(); // nothing saved yet, so no program is started
    h.send(AppEvent::Tray(TrayAction::Settings));
    h.click("Open settings file");
    assert_eq!(h.app.mode(), Some(Mode::Settings));
    let path = h.app.store.path().display().to_string();
    assert!(h.shows(&format!("Couldn't open {path}")));
}

#[test]
fn recording_a_shortcut() {
    let mut h = Harness::new();
    h.send(AppEvent::Tray(TrayAction::Settings));
    let old = h.app.settings.shortcut.clone();

    h.click("Record…");
    h.press(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.mode(), Some(Mode::Settings), "Escape stops recording, not Settings");
    assert_eq!(h.app.draft.as_ref().unwrap().s.shortcut, old);

    h.click("Record…");
    h.press(Key::K, Modifiers::NONE);
    assert!(h.app.draft.as_ref().unwrap().shortcut_error.is_some(), "a bare letter is refused");
    h.press(Key::K, Modifiers { ctrl: true, alt: true, command: !cfg!(target_os = "macos"), ..Modifiers::NONE });
    let draft = h.app.draft.as_ref().unwrap();
    assert!(!draft.recording);
    assert_ne!(draft.s.shortcut, old);
    assert!(Shortcut::parse(&draft.s.shortcut).and_then(Shortcut::validate).is_ok());
}

#[test]
fn update_results_are_shown() {
    let mut h = Harness::new();
    h.send(AppEvent::Tray(TrayAction::Settings));
    assert!(h.shows("View on GitHub"));
    let release_page = updates::release_page_for(updates::UPDATE_REPO, &semver::Version::new(9, 9, 9));
    h.send(AppEvent::Update(Ok(CheckOutcome::Available { version: semver::Version::new(9, 9, 9), release_page })));
    assert!(h.shows("9.9.9 is available."));
    assert!(h.shows("Open the verified release page"));
    h.click("Dismiss");
    assert!(h.shows("Check for Updates"));

    h.send(AppEvent::Update(Err(UpdateError::BadSignature)));
    assert!(h.shows(UpdateError::BadSignature.message()));
    assert!(h.shows("Try Again"));
    assert!(!h.shows("Open the verified release page"));
}

#[test]
fn quit_closes_everything() {
    let mut h = Harness::new();
    h.send(AppEvent::Tray(TrayAction::Settings));
    h.send(AppEvent::Shortcut);
    h.send(AppEvent::Tray(TrayAction::Quit));
    assert!(h.app.quitting);
    assert_eq!(h.app.mode(), None);
}
