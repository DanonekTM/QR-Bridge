//! Find the work area of the monitor under the mouse cursor, and compute where to put
//! a fixed-size popup so it is centered there across mixed-DPI setups.

/// A monitor's usable area, in the units the OS uses for global window positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorArea {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// `Some(scale)` when coordinates are physical pixels and the monitor's scale factor is
    /// known (Windows). `None` when coordinates are physical but the scale is global (X11) —
    /// use the window's current scale. Ignored when `logical` is true.
    pub scale: Option<f64>,
    /// macOS: coordinates are already logical points.
    pub logical: bool,
}

/// Top-left position in egui points for `ViewportCommand::OuterPosition`.
///
/// egui converts points to physical pixels using the window's *current* scale
/// (`current_ppp`), so on physical-pixel platforms we divide by that, while sizing the
/// window with the *target* monitor's scale.
pub fn popup_position(area: MonitorArea, win_pts: (f64, f64), current_ppp: f64) -> (f32, f32) {
    let (x, y) = if area.logical {
        (area.x + (area.w - win_pts.0) / 2.0, area.y + (area.h - win_pts.1) / 2.0)
    } else {
        let target = area.scale.unwrap_or(current_ppp);
        let (ww, wh) = (win_pts.0 * target, win_pts.1 * target);
        let px = area.x + ((area.w - ww) / 2.0).max(0.0);
        let py = area.y + ((area.h - wh) / 2.0).max(0.0);
        (px / current_ppp, py / current_ppp)
    };
    (x.round() as f32, y.round() as f32)
}

/// Pick the monitor containing `(cx, cy)`, else the nearest one.
pub fn monitor_at(monitors: &[(f64, f64, f64, f64)], cx: f64, cy: f64) -> Option<usize> {
    let dist = |&(x, y, w, h): &(f64, f64, f64, f64)| {
        let dx = (x - cx).max(0.0).max(cx - (x + w - 1.0));
        let dy = (y - cy).max(0.0).max(cy - (y + h - 1.0));
        dx * dx + dy * dy
    };
    (0..monitors.len()).min_by(|&a, &b| dist(&monitors[a]).total_cmp(&dist(&monitors[b])))
}

/// `None` when the platform can't tell us (e.g. Wayland) — the compositor places the window.
pub fn cursor_monitor() -> Option<MonitorArea> {
    imp::cursor_monitor()
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;
    use x11rb::protocol::xproto::ConnectionExt as _;

    pub fn cursor_monitor() -> Option<MonitorArea> {
        use crate::platform::Session;
        let session = Session::detect();
        if session == Session::Wayland {
            return None;
        }
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let mons = conn.randr_get_monitors(root, true).ok()?.reply().ok()?;
        let rects: Vec<_> = mons.monitors.iter().map(|m| (m.x as f64, m.y as f64, m.width as f64, m.height as f64)).collect();
        let i = if session == Session::XWayland {
            // XWayland only sees the pointer over X11 windows, so use the primary monitor.
            mons.monitors.iter().position(|m| m.primary).unwrap_or(0).min(rects.len().checked_sub(1)?)
        } else {
            let p = conn.query_pointer(root).ok()?.reply().ok()?;
            monitor_at(&rects, p.root_x as f64, p.root_y as f64)?
        };
        let (x, y, w, h) = rects[i];
        // shortcut: RandR monitor bounds, not the panel-free work area (_NET_WORKAREA spans all monitors).
        Some(MonitorArea { x, y, w, h, scale: None, logical: false })
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    pub fn cursor_monitor() -> Option<MonitorArea> {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) == 0 {
                return None;
            }
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) == 0 {
                return None;
            }
            let (mut dx, mut dy) = (96u32, 96u32);
            let scale = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 { dx as f64 / 96.0 } else { 1.0 };
            let r = info.rcWork;
            Some(MonitorArea {
                x: r.left as f64,
                y: r.top as f64,
                w: (r.right - r.left) as f64,
                h: (r.bottom - r.top) as f64,
                scale: Some(scale),
                logical: false,
            })
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSScreen};

    pub fn cursor_monitor() -> Option<MonitorArea> {
        let mtm = MainThreadMarker::new()?;
        let mouse = NSEvent::mouseLocation();
        let screens = NSScreen::screens(mtm);
        // Cocoa uses a bottom-left origin anchored to the primary screen; winit uses top-left.
        let primary_h = screens.firstObject()?.frame().size.height;
        let frames: Vec<_> = screens.iter().map(|s| (s.frame(), s.visibleFrame())).collect();
        let rects: Vec<_> = frames.iter().map(|(f, _)| (f.origin.x, f.origin.y, f.size.width, f.size.height)).collect();
        let i = monitor_at(&rects, mouse.x, mouse.y)?;
        let v = frames[i].1;
        Some(MonitorArea {
            x: v.origin.x,
            y: primary_h - (v.origin.y + v.size.height),
            w: v.size.width,
            h: v.size.height,
            scale: None,
            logical: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_containing_or_nearest_monitor() {
        let mons = [(0.0, 0.0, 1920.0, 1080.0), (1920.0, 0.0, 3840.0, 2160.0)];
        assert_eq!(monitor_at(&mons, 100.0, 100.0), Some(0));
        assert_eq!(monitor_at(&mons, 2500.0, 1500.0), Some(1));
        assert_eq!(monitor_at(&mons, 9000.0, 50.0), Some(1));
        assert_eq!(monitor_at(&[], 0.0, 0.0), None);
    }

    #[test]
    fn mixed_dpi_centering_windows_style() {
        // Popup currently on a 100% monitor, target is a 200% monitor to the right.
        let area = MonitorArea { x: 1920.0, y: 0.0, w: 3840.0, h: 2120.0, scale: Some(2.0), logical: false };
        let (x, y) = popup_position(area, (340.0, 420.0), 1.0);
        // Physical: window 680x840 on the target; centered at 1920 + (3840-680)/2 = 3500.
        assert_eq!((x, y), (3500.0, 640.0));
        // Same target, but the window is already at 200%: egui will multiply by 2.
        let (x2, _) = popup_position(area, (340.0, 420.0), 2.0);
        assert_eq!(x2, 1750.0);
    }

    #[test]
    fn macos_points_are_passed_through() {
        let area = MonitorArea { x: -1440.0, y: 25.0, w: 1440.0, h: 875.0, scale: None, logical: true };
        assert_eq!(popup_position(area, (340.0, 420.0), 2.0), (-890.0, 253.0));
    }
}
