//! Popup state machine. Pure; the UI renders it and the app drives it.

use crate::qr::QrMatrix;
use crate::qr::worker::JobError;

#[derive(Debug, Default)]
pub enum PopupState {
    #[default]
    Hidden,
    /// Shown without reading the clipboard (tray "Open", second launch, first run).
    Idle {
        first_run: bool,
    },
    Loading {
        id: u64,
    },
    Ready {
        matrix: QrMatrix,
    },
    Failed {
        id: u64,
        error: JobError,
    },
}

impl PopupState {
    pub fn is_visible(&self) -> bool {
        !matches!(self, Self::Hidden)
    }

    /// A new request starts: the previous QR is dropped immediately.
    pub fn start(&mut self, id: u64) {
        *self = Self::Loading { id };
    }

    /// Apply a worker result; ignored unless it answers the request we are waiting for.
    pub fn finish(&mut self, id: u64, result: Result<QrMatrix, JobError>) -> bool {
        match self {
            Self::Loading { id: want } if *want == id => {
                *self = match result {
                    Ok(matrix) => Self::Ready { matrix },
                    Err(error) => Self::Failed { id, error },
                };
                true
            }
            _ => false,
        }
    }

    /// Close: releases the QR matrix.
    pub fn close(&mut self) {
        *self = Self::Hidden;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::ClipboardError;

    #[test]
    fn stale_or_unexpected_results_are_ignored() {
        let m = crate::qr::encode("https://a.example").unwrap();
        let mut s = PopupState::default();
        assert!(!s.finish(1, Ok(m.clone())), "nothing pending");
        s.start(1);
        s.start(2); // replaced
        assert!(!s.finish(1, Ok(m.clone())));
        assert!(matches!(s, PopupState::Loading { id: 2 }));
        assert!(s.finish(2, Ok(m.clone())));
        assert!(matches!(s, PopupState::Ready { .. }));
    }

    #[test]
    fn new_request_clears_old_qr_and_failure_never_shows_it() {
        let m = crate::qr::encode("https://a.example").unwrap();
        let mut s = PopupState::default();
        s.start(1);
        s.finish(1, Ok(m));
        s.start(2);
        assert!(matches!(s, PopupState::Loading { .. }), "old QR cleared immediately");
        s.finish(2, Err(JobError::Clipboard(ClipboardError::Empty)));
        assert!(matches!(s, PopupState::Failed { .. }));
        s.close();
        assert!(!s.is_visible());
    }
}
