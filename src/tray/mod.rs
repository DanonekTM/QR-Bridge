//! System tray icon and menu: Open, Settings, Check for Updates, Quit.

use crate::diagnostics::Category;
use crate::log_event;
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

#[cfg(all(unix, not(target_os = "macos")))]
thread_local! {
    /// Set only on the GTK thread, because the icon can't leave it.
    static GTK_TRAY: std::cell::RefCell<Option<TrayIcon>> = const { std::cell::RefCell::new(None) };
}

impl TrayHandle {
    /// Switch between the monochrome and the colour icon.
    pub fn set_icon(&self, monochrome: bool) {
        match self {
            TrayHandle::Native(t) => set_icon(t, monochrome),
            #[cfg(all(unix, not(target_os = "macos")))]
            TrayHandle::GtkThread(_) => gtk::glib::MainContext::default().invoke(move || {
                GTK_TRAY.with_borrow(|t| {
                    if let Some(t) = t {
                        set_icon(t, monochrome);
                    }
                });
            }),
        }
    }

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

fn set_icon(tray: &TrayIcon, monochrome: bool) {
    #[cfg(target_os = "macos")]
    let result = if monochrome { tray.set_icon_templated(Some(icon(true))) } else { tray.set_icon(Some(icon(false))) };
    #[cfg(not(target_os = "macos"))]
    let result = tray.set_icon(Some(icon(monochrome)));
    if result.is_err() {
        log_event!(Category::Tray, "set_icon_failed");
    }
}

fn build(monochrome: bool) -> Result<TrayIcon, ()> {
    let menu = Menu::new();
    for (id, label) in [("qb-open", "Open"), ("qb-settings", "Settings…"), ("qb-updates", "Check for Updates")] {
        menu.append(&MenuItem::with_id(id, label, true, None)).map_err(|_| ())?;
    }
    menu.append(&PredefinedMenuItem::separator()).map_err(|_| ())?;
    menu.append(&MenuItem::with_id("qb-quit", concat!("Quit ", app_name!()), true, None)).map_err(|_| ())?;
    let builder = TrayIconBuilder::new();
    #[cfg(target_os = "macos")]
    let builder = if monochrome {
        builder.with_icon_templated(icon(true)) // the menu bar picks black or white
    } else {
        builder.with_icon(icon(false))
    };
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon(monochrome));
    builder
        .with_id(crate::brand::BIN)
        .with_tooltip(crate::brand::NAME)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|_| ())
}

/// Create the tray icon. `on_action` runs on a backend thread.
/// Windows/macOS: call on the main thread with the event loop running.
pub fn create(monochrome: bool, on_action: impl Fn(TrayAction) + Send + Sync + 'static) -> Option<TrayHandle> {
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
                match build(monochrome) {
                    Ok(tray) => {
                        GTK_TRAY.set(Some(tray));
                        let _ = tx.send(true);
                        gtk::main();
                        drop(GTK_TRAY.take());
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
        build(monochrome).ok().map(TrayHandle::Native)
    }
}

fn icon(monochrome: bool) -> Icon {
    let png = if monochrome { crate::brand::TRAY_PNG } else { crate::brand::ICON_PNG };
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_mut))]
    let mut d = eframe::icon_data::from_png_bytes(png).expect("bundled icon");
    // Template images use only alpha: keep the white mark, drop the black outline.
    #[cfg(target_os = "macos")]
    if monochrome {
        for px in d.rgba.as_chunks_mut::<4>().0 {
            px[3] = px[0];
        }
    }
    #[cfg(windows)]
    if monochrome && light_taskbar() {
        for px in d.rgba.as_chunks_mut::<4>().0 {
            for c in &mut px[..3] {
                *c = 255 - *c;
            }
        }
    }
    Icon::from_rgba(d.rgba, d.width, d.height).expect("valid icon")
}

/// Whether the taskbar is light, so the monochrome icon should be black.
/// shortcut: read only when the icon is set, watch WM_SETTINGCHANGE if people switch themes while it runs.
#[cfg(windows)]
fn light_taskbar() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::w;
    let (mut light, mut size) = (0u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut light as *mut u32).cast(),
            &mut size,
        )
    };
    status == 0 && light == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monochrome_icon_has_no_background() {
        let d = eframe::icon_data::from_png_bytes(crate::brand::TRAY_PNG).unwrap();
        let alpha = |x: u32, y: u32| d.rgba[((y * d.width + x) * 4 + 3) as usize];
        for (x, y) in [(0, 0), (d.width - 1, 0), (0, d.height - 1), (d.width - 1, d.height - 1)] {
            assert_eq!(alpha(x, y), 0, "corner {x},{y}");
        }
        assert!(d.rgba.as_chunks::<4>().0.contains(&[255; 4]), "the mark itself is solid white");
        icon(true);
        icon(false);
    }
}
