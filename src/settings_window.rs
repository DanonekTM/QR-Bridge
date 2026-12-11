//! The Settings window: General, Shortcut, Updates, Diagnostics, Platform Status.
//! Edits live in a draft; nothing is applied until Save. Cancel discards the draft.

use eframe::egui::{self, RichText};

use crate::app::{App, UpdateUi};
use crate::diagnostics::{self, Category};
use crate::log_event;
use crate::platform::{Status, autostart};
use crate::shortcut::Shortcut;
use crate::updates::CheckOutcome;

enum Action {
    None,
    Save,
    Cancel,
}

pub const SIZE: egui::Vec2 = egui::vec2(480.0, 600.0);

/// Draws Settings into the window. Returns false when Settings should close.
pub fn show(app: &mut App, ui: &mut egui::Ui) -> bool {
    let action = (|| {
        if ui.input(|i| i.viewport().close_requested()) {
            return Action::Cancel;
        }
        let mut action = Action::None;
        egui::Panel::bottom("qb-settings-buttons").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_save = save_blocker(app).is_none();
                if ui.add_enabled(can_save, crate::brand::primary_button("Save")).clicked() {
                    action = Action::Save;
                }
                if ui.button("Cancel").clicked() {
                    action = Action::Cancel;
                }
                if let Some(b) = save_blocker(app) {
                    ui.label(RichText::new(b).small());
                }
            });
            if let Some(e) = app.draft.as_ref().and_then(|d| d.save_error.clone()) {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| body(app, ui));
        });
        // Escape cancels unless the shortcut recorder is capturing keys.
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !app.draft.as_ref().is_some_and(|d| d.recording) {
            action = Action::Cancel;
        }
        action
    })();
    match action {
        Action::None => true,
        Action::Cancel => false,
        Action::Save => !save(app),
    }
}

fn save_blocker(app: &App) -> Option<&'static str> {
    let d = app.draft.as_ref()?;
    if d.recording {
        return Some("Finish recording the shortcut first.");
    }
    if d.s.shortcut != app.settings.shortcut && !matches!(d.tested, Some(Ok(()))) && app.shortcuts.available() {
        return Some("Test the new shortcut before saving.");
    }
    None
}

fn body(app: &mut App, ui: &mut egui::Ui) {
    let summary = app.load_summary.clone();
    let warning = app.shortcut_warning;
    let caps = app.caps.clone();
    let dirs_logs = app.dirs.logs.clone();
    let config_path = app.store.path();
    let active = app.shortcuts.active();

    ui.heading("General");
    {
        let d = app.draft.as_mut().unwrap();
        ui.checkbox(&mut d.s.launch_at_login, concat!("Launch ", app_name!(), " when I log in"));
    }
    ui.separator();

    ui.heading("Shortcut");
    if let Some(w) = warning {
        let hint = if app.shortcuts.available() {
            "Record and test a different shortcut."
        } else {
            concat!("Use `", env!("CARGO_PKG_NAME"), " --trigger` from a custom shortcut in your desktop settings instead.")
        };
        ui.colored_label(ui.visuals().warn_fg_color, format!("{w} {hint}"));
    }
    ui.label(format!("Active shortcut: {}", active.map(|s| s.to_string()).unwrap_or_else(|| "none".into())));
    shortcut_editor(app, ui);
    ui.separator();

    ui.heading("Updates");
    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
    updates_section(app, ui);
    ui.separator();

    ui.heading("Diagnostics");
    {
        let d = app.draft.as_mut().unwrap();
        ui.checkbox(&mut d.s.debug_logging, "Enable debug logging")
            .on_hover_text("Logs technical events only. Links and clipboard contents are never logged.");
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Log folder:");
        ui.add(egui::Label::new(RichText::new(dirs_logs.display().to_string()).monospace()).selectable(true));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Settings file:");
        ui.add(egui::Label::new(RichText::new(config_path.display().to_string()).monospace()).selectable(true));
    });
    if let Some(s) = summary {
        ui.colored_label(ui.visuals().warn_fg_color, s);
    }
    ui.separator();

    ui.heading("Platform Status");
    egui::Grid::new("qb-platform").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label("Session");
        ui.label(caps.session.label());
        ui.end_row();
        for (name, st) in [
            ("Global shortcut", &caps.shortcut),
            ("System tray", &caps.tray),
            ("Popup placement", &caps.popup_placement),
            ("Always on top", &caps.always_on_top),
            ("Launch at login", &caps.autostart),
        ] {
            ui.label(name);
            match st {
                Status::Available => ui.label("Available"),
                Status::Limited(why) => ui.add(egui::Label::new(format!("Potentially limited: {why}")).wrap()),
                Status::Unavailable(why) => ui.add(egui::Label::new(format!("Unavailable: {why}")).wrap()),
            };
            ui.end_row();
        }
    });
}

fn shortcut_editor(app: &mut App, ui: &mut egui::Ui) {
    let available = app.shortcuts.available();
    let d = app.draft.as_mut().unwrap();
    if d.recording {
        // Capture the next key press with its modifiers.
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                // Modifier keys arrive as their own key events; wait for the real key.
                egui::Event::Key { key, pressed: true, modifiers, .. } if !is_modifier(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        ui.label(RichText::new("Press the new shortcut… (Esc to cancel)").strong());
        if let Some((key, mods)) = pressed {
            if key == egui::Key::Escape {
                d.recording = false;
            } else if let Some(sc) = Shortcut::from_egui(key, mods) {
                match sc.validate() {
                    Ok(sc) => {
                        d.s.shortcut = sc.to_string();
                        d.shortcut_error = None;
                        d.tested = None;
                        d.recording = false;
                    }
                    Err(e) => d.shortcut_error = Some(e.message()),
                }
            } else {
                d.shortcut_error = Some(crate::shortcut::ShortcutError::UnsupportedKey.message());
            }
        }
    }
    ui.horizontal(|ui| {
        ui.label("New shortcut:");
        ui.label(RichText::new(&d.s.shortcut).monospace().strong());
        if !d.recording && ui.button("Record…").on_hover_text("Press to record a new key combination").clicked() {
            d.recording = true;
            d.shortcut_error = None;
        }
        if ui.add_enabled(available && !d.recording, egui::Button::new("Test")).clicked() {
            d.tested = Some(
                Shortcut::parse(&d.s.shortcut).map_err(|_| crate::shortcut::RegisterError::Failed).and_then(|sc| app.shortcuts.test(sc)),
            );
        }
    });
    let d = app.draft.as_ref().unwrap();
    if let Some(e) = d.shortcut_error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    match d.tested {
        Some(Ok(())) => {
            ui.label("This shortcut is available.");
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e.message());
        }
        None => {}
    }
}

fn updates_section(app: &mut App, ui: &mut egui::Ui) {
    let mut start = false;
    let mut dismiss = false;
    match &app.update {
        UpdateUi::Idle => start = ui.button("Check for Updates").clicked(),
        UpdateUi::Checking => {
            ui.horizontal(|ui| {
                if !app.prefs.reduce_motion {
                    ui.spinner();
                }
                ui.label("Checking for updates…");
            });
        }
        UpdateUi::Done(Ok(CheckOutcome::UpToDate { current })) => {
            ui.horizontal(|ui| {
                ui.label(format!("You're up to date (version {current})."));
                dismiss = ui.small_button("Dismiss").clicked();
            });
        }
        UpdateUi::Done(Ok(CheckOutcome::Available { version, release_page })) => {
            ui.label(RichText::new(format!("{} {version} is available.", crate::brand::NAME)).strong());
            // Link built from the compiled-in repository + verified version only.
            ui.hyperlink_to("Open the verified release page", release_page);
            ui.label(
                RichText::new("Download and install it manually from that page. Verify the SHA-256 checksum as described in the README.")
                    .small(),
            );
            dismiss = ui.small_button("Dismiss").clicked();
        }
        UpdateUi::Done(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e.message());
            start = ui.button("Try Again").clicked();
        }
    }
    if dismiss {
        app.update = UpdateUi::Idle;
    }
    if start {
        app.start_update_check();
    }
}

/// Validate and apply the draft. Returns true on success (window closes).
fn save(app: &mut App) -> bool {
    let Some(d) = app.draft.as_mut() else { return true };
    let mut new = d.s.clone();
    let mut errors: Vec<String> = Vec::new();

    // Shortcut: never silently replaced; on failure the previous one stays active.
    // An unchanged shortcut is left alone (its startup warning, if any, is already shown).
    if new.shortcut != app.settings.shortcut {
        match Shortcut::parse(&new.shortcut).and_then(Shortcut::validate) {
            Ok(sc) if app.shortcuts.available() => match app.shortcuts.activate(sc) {
                Ok(()) => app.shortcut_warning = None,
                Err(e) => {
                    log_event!(Category::Shortcut, "save_register_failed", reason = e.code());
                    errors.push(format!("{} The previous shortcut is unchanged.", e.message()));
                    new.shortcut = app.settings.shortcut.clone();
                }
            },
            Ok(_) => {} // backend unavailable: store the preference for sessions that support it
            Err(e) => {
                errors.push(e.message().to_string());
                new.shortcut = app.settings.shortcut.clone();
            }
        }
    }

    if (new.launch_at_login != app.settings.launch_at_login || new.launch_at_login != autostart::is_enabled())
        && let Err(e) = autostart::set_enabled(new.launch_at_login)
    {
        log_event!(Category::Platform, "autostart_failed", reason = e.code());
        errors.push(e.message().to_string());
        new.launch_at_login = autostart::is_enabled();
    }

    if new.debug_logging != app.settings.debug_logging {
        diagnostics::configure(new.debug_logging, &app.dirs.logs);
        log_event!(Category::Config, "logging_enabled");
    }

    match app.store.save(&new) {
        Ok(()) => app.settings = new.clone(),
        Err(e) => {
            log_event!(Category::Config, "save_failed", reason = e.code());
            errors.push(e.message().to_string());
            app.settings = new.clone(); // applied for this session, but not persisted
        }
    }

    if errors.is_empty() {
        true
    } else {
        let d = app.draft.as_mut().unwrap();
        d.s = new;
        d.tested = None;
        d.save_error = Some(errors.join(" "));
        false
    }
}

fn is_modifier(k: egui::Key) -> bool {
    use egui::Key as K;
    matches!(k, K::ShiftLeft | K::ShiftRight | K::ControlLeft | K::ControlRight | K::AltLeft | K::AltRight | K::SuperLeft | K::SuperRight)
}
