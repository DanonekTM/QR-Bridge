//! Everything that names or colours the app. To rebrand, edit this file, then the
//! packaging files listed under "Rebranding" in CONTRIBUTING.md.

use eframe::egui::{self, Color32};

/// Display name, as a macro so it can be used inside `concat!`.
#[macro_export]
macro_rules! app_name {
    () => {
        "QR-Bridge"
    };
}

pub const NAME: &str = app_name!();
/// Executable name (from Cargo.toml). Also the Linux icon name and the log/socket file stem.
pub const BIN: &str = env!("CARGO_PKG_NAME");
/// Reverse-DNS id: `{QUALIFIER}.{ORG}.{NAME without "-"}`. Names the macOS launch agent,
/// the Wayland app id, and the Linux desktop/autostart entries.
pub const QUALIFIER: &str = "io.github";
pub const ORG: &str = "danonektm";
pub const APP_ID: &str = "io.github.danonektm.QRBridge";
/// `owner/repo` the update checker trusts; release builds override it with
/// `QR_BRIDGE_UPDATE_REPO` (set to the building repository by the release workflow).
pub const DEFAULT_UPDATE_REPO: &str = "DanonekTM/QR-Bridge";

/// App icon (128×128 PNG rendered from `assets/icon.svg` by `assets/render-icons.sh`).
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon-128.png");
/// Monochrome tray icon: white mark with a thin black outline, no tile (from `assets/tray.svg`).
pub const TRAY_PNG: &[u8] = include_bytes!("../assets/tray-128.png");

/// Accent colours from the logo. Pairs are chosen for ≥4.5:1 text contrast.
pub const ACCENT: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6); // blue-500, the logo arrow
pub const ACCENT_STRONG: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8); // blue-700
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE); // blue-200
pub const ACCENT_LINK_DARK: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA); // blue-400
/// Neutrals matching the icon tile: (panel, widget, widget hovered, text field) per theme.
pub const SURFACES_DARK: [Color32; 4] = [
    Color32::from_rgb(0x0F, 0x17, 0x2A), // slate-900, the icon tile
    Color32::from_rgb(0x1E, 0x29, 0x3B), // slate-800
    Color32::from_rgb(0x33, 0x41, 0x55), // slate-700
    Color32::from_rgb(0x02, 0x06, 0x17), // slate-950
];
pub const SURFACES_LIGHT: [Color32; 4] = [
    Color32::from_rgb(0xF8, 0xFA, 0xFC), // slate-50
    Color32::from_rgb(0xE2, 0xE8, 0xF0), // slate-200
    Color32::from_rgb(0xCB, 0xD5, 0xE1), // slate-300
    Color32::WHITE,
];

/// The main action of a screen: white on blue-700 (6.7:1).
pub fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(ACCENT_STRONG)
}

/// The app icon as a texture, uploaded on first use (the app has a single egui context).
pub fn icon_texture(ctx: &egui::Context) -> egui::TextureHandle {
    static TEXTURE: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();
    TEXTURE
        .get_or_init(|| {
            let d = eframe::icon_data::from_png_bytes(ICON_PNG).expect("bundled icon");
            let image = egui::ColorImage::from_rgba_unmultiplied([d.width as usize, d.height as usize], &d.rgba);
            ctx.load_texture("brand-icon", image, egui::TextureOptions::LINEAR)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_matches_its_parts() {
        assert_eq!(APP_ID, format!("{QUALIFIER}.{ORG}.{}", NAME.replace('-', "")));
    }

    #[test]
    fn icon_decodes() {
        let icon = eframe::icon_data::from_png_bytes(ICON_PNG).unwrap();
        assert_eq!((icon.width, icon.height), (128, 128));
    }
}
