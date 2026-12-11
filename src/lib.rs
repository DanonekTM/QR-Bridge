//! QR-Bridge (name set in `brand.rs`): copy a link, press a shortcut, scan the QR code with your phone.

#[macro_use]
pub mod brand;
pub mod app;
pub mod clipboard;
pub mod diagnostics;
pub mod instance;
pub mod platform;
pub mod popup;
pub mod qr;
pub mod rfc3339;
pub mod settings;
pub mod settings_window;
pub mod shortcut;
pub mod state;
pub mod tray;
pub mod updates;
