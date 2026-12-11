//! The floating QR popup. Never renders the URL: it only ever has the module matrix.

use eframe::egui::{self, Align, Color32, Key, Layout, RichText, Sense, Vec2, WidgetInfo};

use crate::qr;
use crate::state::PopupState;

pub const POPUP_SIZE: Vec2 = Vec2::new(340.0, 420.0);
/// QR side in points; ~7.5 cm on a typical 96-dpi display, comfortable at arm's length.
pub const QR_SIDE: f32 = 288.0;

pub enum PopupAction {
    None,
    Close,
    Retry,
}

pub fn ui(ui: &mut egui::Ui, state: &PopupState, shortcut_label: &str, reduce_motion: bool) -> PopupAction {
    let mut action = PopupAction::None;
    if ui.input(|i| i.key_pressed(Key::Escape) || i.viewport().close_requested()) {
        return PopupAction::Close;
    }

    egui::Frame::central_panel(ui.style()).show(ui, |ui| {
        ui.set_min_size(ui.available_size()); // fill the whole fixed-size window
        ui.horizontal(|ui| {
            // Decorative: the name next to it is the accessible label.
            ui.add(egui::Image::new(&crate::brand::icon_texture(ui.ctx())).fit_to_exact_size(Vec2::splat(20.0)));
            ui.label(RichText::new(crate::brand::NAME).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = ui.add(egui::Button::new(RichText::new("×").size(20.0)).min_size(Vec2::splat(28.0)));
                close.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, "Close"));
                if close.on_hover_text("Close (Esc)").clicked() {
                    action = PopupAction::Close;
                }
            });
        });
        ui.add_space(6.0);

        let x = ui.max_rect().center().x - QR_SIDE / 2.0;
        let rect = egui::Rect::from_min_size(egui::pos2(x, ui.cursor().top()), Vec2::splat(QR_SIDE));
        let resp = ui.allocate_rect(rect, Sense::hover());
        let mut below: Option<&str> = None;
        match state {
            PopupState::Ready { matrix } => {
                resp.widget_info(|| {
                    WidgetInfo::labeled(egui::Role::Image, true, "QR code for the copied link. Scan it with your phone camera.")
                });
                paint_qr(ui, rect, matrix);
                below = Some("Scan with your phone camera");
            }
            PopupState::Loading { .. } => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.centered_and_justified(|ui| {
                        if reduce_motion {
                            ui.label("Generating QR code…");
                        } else {
                            ui.add(egui::Spinner::new().size(32.0))
                                .widget_info(|| WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Generating QR code"));
                        }
                    });
                });
            }
            PopupState::Failed { error, .. } => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(16.0)), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(QR_SIDE / 3.0);
                        ui.label(RichText::new("No QR code").strong().size(18.0));
                        ui.label(error.message());
                        ui.add_space(8.0);
                        if ui.add(crate::brand::primary_button("Retry")).on_hover_text("Read the clipboard again").clicked() {
                            action = PopupAction::Retry;
                        }
                    });
                });
            }
            PopupState::Idle { first_run } => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(16.0)), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(QR_SIDE / 4.0);
                        if *first_run {
                            ui.label(RichText::new(concat!(app_name!(), " is running in the system tray.")).strong());
                            ui.add_space(6.0);
                        }
                        ui.label(format!("Copy a link, then press {shortcut_label} to show it as a QR code."));
                        ui.add_space(8.0);
                        if ui.add(crate::brand::primary_button("Read clipboard now")).clicked() {
                            action = PopupAction::Retry;
                        }
                    });
                });
            }
            PopupState::Hidden => {}
        }
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            if let Some(t) = below {
                ui.label(t);
            }
        });
    });
    action
}

/// Draw the code as vector rectangles snapped to the physical pixel grid.
fn paint_qr(ui: &egui::Ui, rect: egui::Rect, m: &qr::QrMatrix) {
    let ppp = ui.ctx().pixels_per_point();
    let layout = qr::layout(m, (rect.width() * ppp).floor() as u32);
    let side = layout.side_px as f32 / ppp;
    // Center, then snap the origin to a whole physical pixel.
    let origin = rect.center() - Vec2::splat(side / 2.0);
    let origin = egui::pos2((origin.x * ppp).round() / ppp, (origin.y * ppp).round() / ppp);
    let painter = ui.painter_at(rect);
    // White background always, including the quiet zone, regardless of theme.
    painter.rect_filled(egui::Rect::from_min_size(origin, Vec2::splat(side)), 0.0, Color32::WHITE);
    for r in &layout.rects {
        let min = origin + Vec2::new(r.x as f32, r.y as f32) / ppp;
        let size = Vec2::new(r.w as f32, r.h as f32) / ppp;
        painter.rect_filled(egui::Rect::from_min_size(min, size), 0.0, Color32::BLACK);
    }
}
