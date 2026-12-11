#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::mpsc;

use qr_bridge::app::{App, AppEvent, Startup, Waker};
use qr_bridge::brand::{self, NAME};
use qr_bridge::diagnostics::{self, Category};
use qr_bridge::instance::{self, Acquired, Message};
use qr_bridge::platform::{Dirs, autostart};
use qr_bridge::settings::Store;
use qr_bridge::{app_name, log_event, updates};

const HELP: &str = concat!(
    app_name!(),
    " — show the copied link as a QR code.

Usage: ",
    env!("CARGO_PKG_NAME"),
    " [OPTION]

  (no option)          Start ",
    app_name!(),
    ", or bring up the running instance.
  --trigger            Same as pressing the shortcut (for Wayland desktop shortcuts).
  --settings           Open the Settings window.
  --disable-autostart  Remove the launch-at-login entry and exit (used by uninstallers).
  --version            Print the version and exit.
  --help               Print this help and exit.
"
);

fn main() -> ExitCode {
    let msg = match std::env::args().nth(1).as_deref() {
        None => Message::Open,
        Some("--trigger") => Message::Trigger,
        Some("--settings") => Message::Settings,
        Some("--disable-autostart") => {
            return match autostart::set_enabled(false) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{}", e.message());
                    ExitCode::FAILURE
                }
            };
        }
        Some("--version") => {
            println!("{NAME} {} (updates from {})", env!("CARGO_PKG_VERSION"), updates::UPDATE_REPO);
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprintln!("Unknown option: {other}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };

    let Some(dirs) = Dirs::resolve() else {
        eprintln!("{NAME} could not find your home folder.");
        return ExitCode::FAILURE;
    };

    // Single instance first: a second launch only signals the first one.
    let (tx, rx) = mpsc::channel();
    let waker = Waker::default();
    let (itx, iw) = (tx.clone(), waker.clone());
    let _guard = match instance::acquire(&dirs.runtime, msg, move |m| {
        let _ = itx.send(AppEvent::Ipc(m));
        iw.wake();
    }) {
        Ok(Acquired::Primary(g)) => g,
        Ok(Acquired::Delivered) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{NAME} could not start: {}", e.message());
            return ExitCode::FAILURE;
        }
    };

    let mut store = Store::new(dirs.config.clone());
    let (settings, report) = store.load();
    diagnostics::configure(settings.debug_logging, &dirs.logs);
    log_event!(Category::Lifecycle, "launch", recovered = report.summary().is_some());
    let first_run = !settings.first_run_done;

    let startup = Startup {
        store,
        settings,
        load_summary: report.summary(),
        first_run,
        dirs,
        events: rx,
        sender: tx,
        waker,
        initial: (msg != Message::Open).then_some(msg),
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(NAME)
            .with_app_id(brand::APP_ID)
            .with_icon(std::sync::Arc::new(eframe::icon_data::from_png_bytes(brand::ICON_PNG).expect("bundled icon")))
            .with_inner_size([1.0, 1.0])
            // eframe shows the root window after its first paint; keep that moment off-screen and unfocused.
            .with_position([-10_000.0, -10_000.0])
            .with_active(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_visible(false),
        // Under Wayland, run the window through XWayland when it exists: native Wayland
        // windows can't be hidden or placed, and KWin keeps a resized window at its old size.
        // shortcut: a Wayland session without XWayland still uses native Wayland, where KWin
        // shows the window blank (1×1); fix the resize handshake if such setups get reported.
        #[cfg(all(unix, not(target_os = "macos")))]
        event_loop_builder: (qr_bridge::platform::Session::detect() == qr_bridge::platform::Session::XWayland).then(|| {
            Box::new(|b: &mut eframe::EventLoopBuilder<eframe::UserEvent>| {
                use winit::platform::x11::EventLoopBuilderExtX11 as _;
                b.with_x11();
            }) as eframe::EventLoopBuilderHook
        }),
        run_and_return: true,
        persist_window: false,
        ..Default::default()
    };
    match eframe::run_native(NAME, options, Box::new(|cc| Ok(Box::new(App::new(cc, startup))))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // shortcut: eframe error text may be shown to the user; it never contains URLs.
            eprintln!("{NAME} could not open its window: {e}");
            ExitCode::FAILURE
        }
    }
}
