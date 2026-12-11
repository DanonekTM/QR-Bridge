//! System tray icon and menu: Open, Settings, Check for Updates, Quit.

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Settings,
    CheckUpdates,
    Quit,
}

const IDS: [(&str, TrayAction); 4] = [
    ("qb-open", TrayAction::Open),
    ("qb-settings", TrayAction::Settings),
    ("qb-updates", TrayAction::CheckUpdates),
    ("qb-quit", TrayAction::Quit),
];

/// Keeps the tray alive; dropping it removes the icon.
pub enum TrayHandle {
    #[allow(dead_code)]
    Native(TrayIcon),
    /// Linux: the icon lives on a dedicated GTK thread.
    #[cfg(all(unix, not(target_os = "macos")))]
    GtkThread(Option<std::thread::JoinHandle<()>>),
}

impl TrayHandle {
    /// Remove the icon now (Quit path).
    pub fn shutdown(self) {
        match self {
            TrayHandle::Native(t) => drop(t),
            #[cfg(all(unix, not(target_os = "macos")))]
            TrayHandle::GtkThread(h) => {
                gtk::glib::MainContext::default().invoke(gtk::main_quit);
                if let Some(h) = h {
                    let _ = h.join();
                }
            }
        }
    }
}

fn build() -> Result<TrayIcon, ()> {
    let menu = Menu::new();
    for (id, label) in [("qb-open", "Open"), ("qb-settings", "Settings…"), ("qb-updates", "Check for Updates")] {
        menu.append(&MenuItem::with_id(id, label, true, None)).map_err(|_| ())?;
    }
    menu.append(&PredefinedMenuItem::separator()).map_err(|_| ())?;
    menu.append(&MenuItem::with_id("qb-quit", concat!("Quit ", app_name!()), true, None)).map_err(|_| ())?;
    TrayIconBuilder::new()
        .with_id(crate::brand::BIN)
        .with_tooltip(crate::brand::NAME)
        .with_icon(icon())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|_| ())
}

/// Create the tray icon. `on_action` runs on a backend thread.
/// Windows/macOS: call on the main thread with the event loop running.
pub fn create(on_action: impl Fn(TrayAction) + Send + Sync + 'static) -> Option<TrayHandle> {
    let on_action = std::sync::Arc::new(on_action);
    let a = on_action.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if let Some((_, act)) = IDS.iter().find(|(id, _)| e.id.0 == *id) {
            a(*act);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            on_action(TrayAction::Open);
        }
    }));

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        let h = std::thread::Builder::new()
            .name("tray-gtk".into())
            .spawn(move || {
                if gtk::init().is_err() {
                    let _ = tx.send(false);
                    return;
                }
                match build() {
                    Ok(tray) => {
                        let _ = tx.send(true);
                        gtk::main();
                        drop(tray);
                    }
                    Err(()) => {
                        let _ = tx.send(false);
                    }
                }
            })
            .ok()?;
        rx.recv().ok()?.then_some(TrayHandle::GtkThread(Some(h)))
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        build().ok().map(TrayHandle::Native)
    }
}

fn icon() -> Icon {
    let d = eframe::icon_data::from_png_bytes(crate::brand::ICON_PNG).expect("bundled icon");
    Icon::from_rgba(d.rgba, d.width, d.height).expect("valid icon")
}
