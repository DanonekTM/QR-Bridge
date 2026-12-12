//! Application lifecycle: event routing, popup/settings windows, clean shutdown.
//!
//! Everything is drawn in the root window, because eframe only gives the root window an
//! accessibility tree (screen readers can't see child viewports). The root is hidden when
//! nothing is open and is reshaped into the popup, Settings or the startup-error dialog.
//! If the popup and Settings are both open, the most recently requested one is shown and the
//! other comes back when it closes.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::brand::NAME;

use eframe::egui::{self, ViewportCommand, ViewportId};

use crate::diagnostics::Category;
use crate::instance::Message;
use crate::log_event;
use crate::platform::cursor::{self, MonitorArea};
use crate::platform::prefs::A11yPrefs;
use crate::platform::{Capabilities, Dirs};
use crate::popup::{self, POPUP_SIZE, PopupAction};
use crate::qr::QrWorker;
use crate::settings::{Settings, Store};
use crate::shortcut::{RegisterError, Shortcut, ShortcutManager};
use crate::state::PopupState;
use crate::tray::{self, TrayAction, TrayHandle};
use crate::updates::{self, CheckOutcome, UpdateError};

pub enum AppEvent {
    Shortcut,
    Tray(TrayAction),
    Ipc(Message),
    Update(Result<CheckOutcome, UpdateError>),
}

/// Lets backend threads wake the UI once the egui context exists.
#[derive(Clone, Default)]
pub struct Waker(Arc<OnceLock<egui::Context>>);

impl Waker {
    pub fn wake(&self) {
        if let Some(c) = self.0.get() {
            c.request_repaint();
        }
    }
}

pub enum UpdateUi {
    Idle,
    Checking,
    Done(Result<CheckOutcome, UpdateError>),
}

pub struct SettingsDraft {
    pub s: Settings,
    pub recording: bool,
    pub shortcut_error: Option<&'static str>,
    /// Result of testing the drafted shortcut, if it differs from the active one.
    pub tested: Option<Result<(), RegisterError>>,
    pub save_error: Option<String>,
}

pub struct Startup {
    pub store: Store,
    pub settings: Settings,
    pub load_summary: Option<String>,
    pub first_run: bool,
    pub dirs: Dirs,
    pub events: Receiver<AppEvent>,
    pub sender: Sender<AppEvent>,
    pub waker: Waker,
    pub initial: Option<Message>,
}

pub struct App {
    pub(crate) events: Receiver<AppEvent>,
    pub(crate) sender: Sender<AppEvent>,
    pub(crate) waker: Waker,
    worker: QrWorker,
    pub(crate) popup: PopupState,
    placement: Option<(MonitorArea, f32)>,
    focus_pending: bool,
    /// Which of popup/Settings was requested last.
    front: Mode,
    /// The window shape last applied to the root window.
    shown: Option<Mode>,
    pub(crate) settings_open: bool,
    pub(crate) settings: Settings,
    pub(crate) draft: Option<SettingsDraft>,
    pub(crate) store: Store,
    pub(crate) shortcuts: ShortcutManager,
    pub(crate) tray: Option<TrayHandle>,
    pub(crate) caps: Capabilities,
    pub(crate) prefs: A11yPrefs,
    pub(crate) load_summary: Option<String>,
    pub(crate) shortcut_warning: Option<&'static str>,
    pub(crate) update: UpdateUi,
    pub(crate) dirs: Dirs,
    fatal: Option<String>,
    quitting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Popup,
    Settings,
    Fatal,
}

const FATAL_SIZE: egui::Vec2 = egui::vec2(420.0, 220.0);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, st: Startup) -> Self {
        let ctx = cc.egui_ctx.clone();
        let _ = st.waker.0.set(ctx.clone());
        let prefs = crate::platform::prefs::detect();
        apply_visuals(&ctx, prefs);

        // Worker results wake the UI.
        let w = st.waker.clone();
        let worker = QrWorker::spawn(crate::qr::worker::system_clipboard(), Box::new(move || w.wake()));

        // Global shortcut (created on the event-loop thread).
        let mut shortcuts = ShortcutManager::new();
        let (tx, w) = (st.sender.clone(), st.waker.clone());
        ShortcutManager::set_handler(move || {
            let _ = tx.send(AppEvent::Shortcut);
            w.wake();
        });
        let mut shortcut_warning = None;
        match Shortcut::parse(&st.settings.shortcut).and_then(Shortcut::validate) {
            Ok(sc) => {
                if let Err(e) = shortcuts.activate(sc) {
                    log_event!(Category::Shortcut, "register_failed", reason = e.code());
                    shortcut_warning = Some(e.message());
                } else {
                    log_event!(Category::Shortcut, "registered");
                }
            }
            Err(e) => shortcut_warning = Some(e.message()),
        }

        let (tx, w) = (st.sender.clone(), st.waker.clone());
        let tray = tray::create(st.settings.monochrome_tray_icon, move |a| {
            let _ = tx.send(AppEvent::Tray(a));
            w.wake();
        });
        log_event!(Category::Tray, "tray_init", ok = tray.is_some());

        let caps = Capabilities::detect(shortcuts.available(), tray.is_some());
        let fatal = (tray.is_none() && shortcuts.active().is_none()).then(|| {
            log_event!(Category::Lifecycle, "no_tray_no_shortcut");
            format!("{NAME} can't run here: no system tray is available and the global shortcut couldn't be registered, so there would be no way to use it.\n\nOn Wayland, enable a StatusNotifier/AppIndicator tray (e.g. the GNOME AppIndicator extension), or run {NAME} in an X11 session.")
        });

        let mut app = Self {
            events: st.events,
            sender: st.sender,
            waker: st.waker,
            worker,
            popup: PopupState::Hidden,
            placement: None,
            focus_pending: false,
            front: Mode::Popup,
            shown: None,
            settings_open: false,
            settings: st.settings,
            draft: None,
            store: st.store,
            shortcuts,
            tray,
            caps,
            prefs,
            load_summary: st.load_summary,
            shortcut_warning,
            update: UpdateUi::Idle,
            dirs: st.dirs,
            fatal,
            quitting: false,
        };
        if app.fatal.is_none() {
            // Without shortcut support nothing in Settings can fix it, so don't open it at every start.
            if app.shortcut_warning.is_some() && app.shortcuts.available() {
                app.open_settings();
            }
            if st.first_run {
                app.show_idle(&ctx, true);
                app.settings.first_run_done = true;
                let s = app.settings.clone();
                let _ = app.store.save(&s);
            }
            match st.initial {
                Some(Message::Trigger) => app.trigger(&ctx),
                Some(Message::Settings) => app.open_settings(),
                _ => {}
            }
        }
        log_event!(Category::Lifecycle, "started");
        app
    }

    fn handle(&mut self, ctx: &egui::Context, ev: AppEvent) {
        match ev {
            AppEvent::Shortcut | AppEvent::Ipc(Message::Trigger) => self.trigger(ctx),
            AppEvent::Tray(TrayAction::Open) | AppEvent::Ipc(Message::Open) => self.show_idle(ctx, false),
            AppEvent::Tray(TrayAction::Settings) | AppEvent::Ipc(Message::Settings) => self.open_settings(),
            AppEvent::Tray(TrayAction::CheckUpdates) => {
                self.open_settings();
                self.start_update_check();
            }
            AppEvent::Tray(TrayAction::Quit) => self.quit(),
            AppEvent::Update(r) => {
                log_event!(Category::Update, "check_done", result = r.as_ref().err().map(|e| e.code()).unwrap_or("ok"));
                self.update = UpdateUi::Done(r);
            }
        }
    }

    /// Shortcut press or explicit Retry: read the clipboard once and (re)generate.
    pub(crate) fn trigger(&mut self, ctx: &egui::Context) {
        if self.fatal.is_some() {
            return;
        }
        let id = self.worker.request();
        self.popup.start(id);
        log_event!(Category::Qr, "request", generation = id);
        self.place_popup(ctx);
    }

    fn show_idle(&mut self, ctx: &egui::Context, first_run: bool) {
        if self.popup.is_visible() {
            self.front = Mode::Popup; // already open: bring it to the front
            self.focus_pending = true;
            self.wake();
            return;
        }
        self.popup = PopupState::Idle { first_run };
        self.place_popup(ctx);
    }

    /// Show the popup centred on the monitor under the cursor (again, if it is already open).
    fn place_popup(&mut self, ctx: &egui::Context) {
        let ppp = ctx.input(|i| i.raw.viewports.get(&ViewportId::ROOT).and_then(|v| v.native_pixels_per_point)).unwrap_or(1.0);
        self.placement = cursor::cursor_monitor().map(|a| (a, ppp));
        self.front = Mode::Popup;
        self.shown = None; // re-apply size and position
        self.wake();
    }

    /// Run `ui()` even while the root window is hidden, so it can show itself.
    fn wake(&self) {
        if let Some(c) = self.waker.0.get() {
            c.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
            c.request_repaint();
        }
    }

    pub(crate) fn open_settings(&mut self) {
        if self.draft.is_none() {
            self.draft =
                Some(SettingsDraft { s: self.settings.clone(), recording: false, shortcut_error: None, tested: None, save_error: None });
        }
        self.settings_open = true;
        self.front = Mode::Settings;
        self.focus_pending = true;
        self.wake();
    }

    pub(crate) fn start_update_check(&mut self) {
        if matches!(self.update, UpdateUi::Checking) {
            return;
        }
        self.update = UpdateUi::Checking;
        log_event!(Category::Update, "check_start");
        let (tx, w) = (self.sender.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let t = updates::UreqTransport::new(updates::fetch::TIMEOUT);
            let r = updates::check_for_updates(&t, Duration::from_secs(3));
            let _ = tx.send(AppEvent::Update(r));
            w.wake();
        });
    }

    fn close_popup(&mut self) {
        self.worker.cancel();
        self.popup.close();
        self.placement = None;
        log_event!(Category::Popup, "closed");
    }

    /// Immediate clean shutdown.
    pub(crate) fn quit(&mut self) {
        log_event!(Category::Lifecycle, "quit");
        self.close_popup();
        self.settings_open = false;
        self.draft = None;
        self.shortcuts.unregister_all();
        if let Some(t) = self.tray.take() {
            t.shutdown();
        }
        self.quitting = true;
        if let Some(c) = self.waker.0.get() {
            c.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            c.request_repaint();
        }
    }

    fn mode(&self) -> Option<Mode> {
        if self.quitting {
            None
        } else if self.fatal.is_some() {
            Some(Mode::Fatal)
        } else {
            match (self.popup.is_visible(), self.settings_open) {
                (true, true) => Some(self.front),
                (true, false) => Some(Mode::Popup),
                (false, true) => Some(Mode::Settings),
                (false, false) => None,
            }
        }
    }

    /// Reshape the root window for `mode`, or hide it.
    fn apply_window(&mut self, ctx: &egui::Context, mode: Option<Mode>) {
        let Some(mode) = mode else {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            return;
        };
        let (title, size, is_popup) = match mode {
            Mode::Popup => (NAME, POPUP_SIZE, true),
            Mode::Settings => (concat!(app_name!(), " Settings"), crate::settings_window::SIZE, false),
            Mode::Fatal => (NAME, FATAL_SIZE, false),
        };
        let cmds = [
            ViewportCommand::Title(title.into()),
            ViewportCommand::Decorations(!is_popup),
            ViewportCommand::WindowLevel(if is_popup { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }),
            ViewportCommand::MinInnerSize(size),
            ViewportCommand::MaxInnerSize(size),
            ViewportCommand::InnerSize(size),
        ];
        for c in cmds {
            ctx.send_viewport_cmd(c);
        }
        let ppp = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
        let area = if is_popup { self.placement.map(|(a, _)| a) } else { cursor::cursor_monitor() };
        if let Some(area) = area {
            let (x, y) = cursor::popup_position(area, (size.x as f64, size.y as f64), ppp as f64);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        self.focus_pending = true;
    }

    fn show_popup(&mut self, ui: &mut egui::Ui) {
        // Mixed DPI: once the window knows its real scale, re-center with it.
        let native = ui.input(|i| i.viewport().native_pixels_per_point);
        if let (Some(native), Some((area, assumed))) = (native, self.placement.as_mut())
            && (native - *assumed).abs() > 0.01
        {
            *assumed = native;
            let (x, y) = cursor::popup_position(*area, (POPUP_SIZE.x as f64, POPUP_SIZE.y as f64), native as f64);
            ui.ctx().send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        let shortcut_label = self.shortcuts.active().map(|s| s.to_string()).unwrap_or_else(|| format!("the {NAME} shortcut"));
        match popup::ui(ui, &self.popup, &shortcut_label, self.prefs.reduce_motion) {
            PopupAction::Close => self.close_popup(),
            PopupAction::Retry => {
                let ctx = ui.ctx().clone();
                self.trigger(&ctx)
            }
            PopupAction::None => {}
        }
    }

    fn show_fatal(&mut self, ui: &mut egui::Ui) {
        let msg = self.fatal.clone().unwrap_or_default();
        let mut quit = ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape));
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(format!("{NAME} can't start"));
            ui.label(&msg);
            ui.add_space(8.0);
            quit |= ui.button("Quit").clicked();
        });
        if quit {
            self.quit();
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(ev) = self.events.try_recv() {
            self.handle(ctx, ev);
        }
        if let Some(r) = self.worker.poll() {
            let outcome = r.result.as_ref().err().map(|e| e.code()).unwrap_or("ok");
            if self.popup.finish(r.id, r.result) {
                log_event!(Category::Qr, "result", generation = r.id, outcome = outcome);
            }
        }
        if self.mode() != self.shown {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        }
        if matches!(self.update, UpdateUi::Checking) || matches!(self.popup, PopupState::Loading { .. }) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mode = self.mode();
        if mode != self.shown {
            self.apply_window(&ctx, mode);
            self.shown = mode;
        }
        let Some(mode) = mode else {
            // eframe shows the root window after its first paint; keep it hidden while nothing is open.
            if ctx.input(|i| i.viewport().visible()) != Some(false) {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                ctx.request_repaint();
            }
            return;
        };
        // The root window is the only window: its close button closes the current view, not the app.
        if mode != Mode::Fatal && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if std::mem::take(&mut self.focus_pending) {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        match mode {
            Mode::Fatal => self.show_fatal(ui),
            Mode::Popup => self.show_popup(ui),
            Mode::Settings => {
                if !crate::settings_window::show(self, ui) {
                    self.settings_open = false;
                    self.draft = None;
                }
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

pub fn apply_visuals(ctx: &egui::Context, prefs: A11yPrefs) {
    use crate::brand::{ACCENT, ACCENT_LINK_DARK, ACCENT_SOFT, ACCENT_STRONG, SURFACES_DARK, SURFACES_LIGHT};
    for (theme, mut v) in [(egui::Theme::Dark, egui::Visuals::dark()), (egui::Theme::Light, egui::Visuals::light())] {
        // Brand accent: selection fill + text/focus stroke pairs keep ≥4.5:1 contrast.
        let dark = theme == egui::Theme::Dark;
        let (sel_bg, sel_fg) = if dark { (ACCENT_STRONG, ACCENT_SOFT) } else { (ACCENT_SOFT, ACCENT_STRONG) };
        v.selection = egui::style::Selection { bg_fill: sel_bg, stroke: egui::Stroke::new(1.0, sel_fg) };
        v.hyperlink_color = if dark { ACCENT_LINK_DARK } else { ACCENT_STRONG };
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        let [panel, widget, hovered, field] = if dark { SURFACES_DARK } else { SURFACES_LIGHT };
        (v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color) = (panel, panel, field, widget);
        for (w, fill) in [(&mut v.widgets.inactive, widget), (&mut v.widgets.hovered, hovered), (&mut v.widgets.active, hovered)] {
            (w.bg_fill, w.weak_bg_fill) = (fill, fill);
        }
        if prefs.high_contrast {
            let (fg, bg) = if dark { (egui::Color32::WHITE, egui::Color32::BLACK) } else { (egui::Color32::BLACK, egui::Color32::WHITE) };
            v.override_text_color = Some(fg);
            v.panel_fill = bg;
            v.window_fill = bg;
            v.extreme_bg_color = bg;
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                w.bg_stroke = egui::Stroke::new(2.0, fg);
                w.fg_stroke = egui::Stroke::new(2.0, fg);
            }
            v.selection.stroke = egui::Stroke::new(2.0, fg);
        }
        ctx.set_visuals_of(theme, v);
    }
    if prefs.reduce_motion {
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
