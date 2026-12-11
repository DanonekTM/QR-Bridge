//! Local QR encoding (EC level M, smallest version, 4-module quiet zone),
//! vector geometry for crisp rendering, and the async worker.

pub mod worker;
pub use worker::{Job, JobResult, QrWorker};

use qrcode::{EcLevel, QrCode};

/// Standard quiet zone width in modules.
pub const QUIET_ZONE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrError {
    /// The payload exceeds QR capacity at EC level M (version 40).
    TooLong,
    /// Unexpected encoder failure.
    Internal,
}

impl QrError {
    pub fn code(self) -> &'static str {
        match self {
            Self::TooLong => "qr_capacity_exceeded",
            Self::Internal => "qr_internal",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::TooLong => "This link is too long to fit in a QR code.",
            Self::Internal => "Couldn't create the QR code.",
        }
    }
}

/// Encoded QR module matrix, quiet zone NOT included. Holds no copy of the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    width: usize,
    dark: Vec<bool>,
    version: i16,
}

impl QrMatrix {
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn version(&self) -> i16 {
        self.version
    }
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.width + x]
    }
    /// Width including the quiet zone on both sides.
    pub fn total_modules(&self) -> usize {
        self.width + 2 * QUIET_ZONE
    }
}

/// Encode with error correction level M at the smallest version that fits.
pub fn encode(payload: &str) -> Result<QrMatrix, QrError> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M).map_err(|e| match e {
        qrcode::types::QrError::DataTooLong => QrError::TooLong,
        _ => QrError::Internal,
    })?;
    let version = match code.version() {
        qrcode::Version::Normal(v) => v,
        qrcode::Version::Micro(_) => return Err(QrError::Internal),
    };
    Ok(QrMatrix { width: code.width(), dark: code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect(), version })
}

/// A dark rectangle in physical pixels, relative to the QR's top-left (quiet zone included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Vector layout of a QR code for a given target size in physical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrLayout {
    /// Integer pixels per module, so every edge lands on the pixel grid.
    pub module_px: u32,
    /// Side of the full code including quiet zone, in physical pixels.
    pub side_px: u32,
    /// Dark rectangles (horizontal runs merged).
    pub rects: Vec<PxRect>,
}

/// Lay out the matrix as rectangles snapped to whole physical pixels.
/// The result is drawn as vector shapes at display size; no bitmap is scaled.
pub fn layout(m: &QrMatrix, target_px: u32) -> QrLayout {
    let total = m.total_modules() as u32;
    let module_px = (target_px / total).max(1);
    let mut rects = Vec::new();
    for y in 0..m.width {
        let mut x = 0;
        while x < m.width {
            if m.is_dark(x, y) {
                let start = x;
                while x < m.width && m.is_dark(x, y) {
                    x += 1;
                }
                rects.push(PxRect {
                    x: (start + QUIET_ZONE) as u32 * module_px,
                    y: (y + QUIET_ZONE) as u32 * module_px,
                    w: (x - start) as u32 * module_px,
                    h: module_px,
                });
            } else {
                x += 1;
            }
        }
    }
    QrLayout { module_px, side_px: total * module_px, rects }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rasterize the layout (test-only) and decode it with an independent decoder.
    fn decode(l: &QrLayout) -> (String, rqrr::MetaData) {
        let side = l.side_px as usize;
        let mut img = vec![255u8; side * side];
        for r in &l.rects {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    img[y as usize * side + x as usize] = 0;
                }
            }
        }
        let mut prep = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| img[y * side + x]);
        let grids = prep.detect_grids();
        assert_eq!(grids.len(), 1);
        let (meta, content) = grids[0].decode().expect("decodes");
        (content, meta)
    }

    #[test]
    fn roundtrip_and_ec_level_m() {
        let url = "https://example.com/path?q=1&x=%20#frag";
        let m = encode(url).unwrap();
        let (content, meta) = decode(&layout(&m, 300));
        assert_eq!(content, url);
        // rqrr reports ECC level as the raw format bits: M == 0.
        assert_eq!(meta.ecc_level, 0, "expected error correction level M");
        assert_eq!(meta.version.0 as i16, m.version());
    }

    #[test]
    fn smallest_version_chosen() {
        // Byte-mode capacity at level M: v1 = 14 bytes, v2 = 26 bytes.
        assert_eq!(encode("https://a.bc/d").unwrap().version(), 1); // 14 bytes
        assert_eq!(encode("https://example.com").unwrap().version(), 2); // 19 bytes
        assert_eq!(encode(&"x".repeat(27)).unwrap().version(), 3);
    }

    #[test]
    fn capacity_limit() {
        // Version 40-M byte capacity is 2331 bytes.
        assert_eq!(encode(&"x".repeat(2331)).unwrap().version(), 40);
        assert_eq!(encode(&"x".repeat(2332)), Err(QrError::TooLong));
    }

    #[test]
    fn layout_is_pixel_aligned_with_quiet_zone() {
        let m = encode("https://example.com/").unwrap();
        let l = layout(&m, 290);
        let total = m.total_modules() as u32; // 25 + 8 = 33
        assert_eq!(l.module_px, 290 / total);
        assert_eq!(l.side_px, total * l.module_px);
        let qz = QUIET_ZONE as u32 * l.module_px;
        let dark: u32 = l.rects.iter().map(|r| r.w / l.module_px).sum();
        let expected = (0..m.width()).flat_map(|y| (0..m.width()).map(move |x| (x, y))).filter(|&(x, y)| m.is_dark(x, y)).count();
        assert_eq!(dark as usize, expected);
        for r in &l.rects {
            assert!(r.x >= qz && r.y >= qz && r.x + r.w <= l.side_px - qz && r.y + r.h <= l.side_px - qz);
            assert_eq!(r.x % l.module_px, 0);
            assert_eq!(r.h, l.module_px);
        }
    }

    #[test]
    fn decodes_at_multiple_display_scales() {
        let url = "https://example.org/a-much-longer-path/with/segments?and=query&more=values#section-2";
        let m = encode(url).unwrap();
        for target in [200, 288, 432, 576] {
            assert_eq!(decode(&layout(&m, target)).0, url, "target {target}");
        }
    }
}
