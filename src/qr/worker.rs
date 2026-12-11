//! Background worker: reads the clipboard once per job, validates, encodes.
//! Results travel back over a channel tagged with a generation ID; the UI keeps only the latest.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use super::{QrError, QrMatrix};
use crate::clipboard::{self, ClipboardError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobError {
    Clipboard(ClipboardError),
    Qr(QrError),
}

impl JobError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Clipboard(e) => e.code(),
            Self::Qr(e) => e.code(),
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Clipboard(e) => e.message(),
            Self::Qr(e) => e.message(),
        }
    }
}

pub struct Job {
    pub id: u64,
}

pub struct JobResult {
    pub id: u64,
    pub result: Result<QrMatrix, JobError>,
}

/// Source of clipboard text; swapped out in tests.
pub type ClipboardSource = Box<dyn Fn() -> Result<String, ClipboardError> + Send>;

pub struct QrWorker {
    jobs: Option<Sender<Job>>,
    results: Receiver<JobResult>,
    latest: Arc<AtomicU64>,
    next_id: u64,
    handle: Option<thread::JoinHandle<()>>,
}

impl QrWorker {
    /// `notify` is called after each result is queued (used to wake the UI).
    pub fn spawn(source: ClipboardSource, notify: Box<dyn Fn() + Send>) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (res_tx, res_rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_w = latest.clone();
        let handle = thread::Builder::new()
            .name("qr-worker".into())
            .spawn(move || {
                while let Ok(mut job) = job_rx.recv() {
                    // Collapse queued jobs: only the newest matters.
                    while let Ok(newer) = job_rx.try_recv() {
                        job = newer;
                    }
                    if job.id != latest_w.load(Ordering::SeqCst) {
                        continue;
                    }
                    let result = process(&source, &latest_w, job.id);
                    let Some(result) = result else { continue };
                    if res_tx.send(JobResult { id: job.id, result }).is_err() {
                        break;
                    }
                    notify();
                }
            })
            .expect("spawn qr worker");
        Self { jobs: Some(job_tx), results: res_rx, latest, next_id: 0, handle: Some(handle) }
    }

    /// Start a new request, superseding any pending one. Returns its generation ID.
    pub fn request(&mut self) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.latest.store(id, Ordering::SeqCst);
        if let Some(tx) = &self.jobs {
            let _ = tx.send(Job { id });
        }
        id
    }

    /// Invalidate pending work (popup closed). Late results will be dropped.
    pub fn cancel(&mut self) {
        self.next_id += 1;
        self.latest.store(self.next_id, Ordering::SeqCst);
        while self.results.try_recv().is_ok() {}
    }

    /// Latest result if it matches the current generation; stale ones are discarded.
    pub fn poll(&mut self) -> Option<JobResult> {
        let mut out = None;
        while let Ok(r) = self.results.try_recv() {
            if r.id == self.latest.load(Ordering::SeqCst) {
                out = Some(r);
            }
        }
        out
    }

    pub fn current_id(&self) -> u64 {
        self.latest.load(Ordering::SeqCst)
    }
}

impl Drop for QrWorker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs.take(); // closes the channel, worker loop ends
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn process(source: &ClipboardSource, latest: &AtomicU64, id: u64) -> Option<Result<QrMatrix, JobError>> {
    let text = match source() {
        Ok(t) => t,
        Err(e) => return Some(Err(JobError::Clipboard(e))),
    };
    let url = clipboard::validate_url(&text);
    drop(text);
    let url = match url {
        Ok(u) => u,
        Err(e) => return Some(Err(JobError::Clipboard(e))),
    };
    if latest.load(Ordering::SeqCst) != id {
        return None;
    }
    let matrix = super::encode(&url).map_err(JobError::Qr);
    drop(url); // the URL is not kept past encoding
    Some(matrix)
}

/// Production clipboard source.
pub fn system_clipboard() -> ClipboardSource {
    Box::new(clipboard::read_text_once)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    fn wait(w: &mut QrWorker) -> JobResult {
        let start = Instant::now();
        loop {
            if let Some(r) = w.poll() {
                return r;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn latest_request_wins_and_stale_results_are_dropped() {
        // Each read returns the next queued value; first read is slow.
        let values = Arc::new(Mutex::new(vec!["https://second.example", "https://first.example"]));
        let reads = Arc::new(AtomicU64::new(0));
        let (v, r) = (values.clone(), reads.clone());
        let src: ClipboardSource = Box::new(move || {
            if r.fetch_add(1, Ordering::SeqCst) == 0 {
                thread::sleep(Duration::from_millis(150));
            }
            Ok(v.lock().unwrap().pop().unwrap_or("https://later.example").to_string())
        });
        let mut w = QrWorker::spawn(src, Box::new(|| {}));
        let first = w.request();
        thread::sleep(Duration::from_millis(30)); // first job is in progress
        let second = w.request();
        assert!(second > first);
        let res = wait(&mut w);
        assert_eq!(res.id, second);
        let m = res.result.unwrap();
        assert_eq!(m, super::super::encode("https://second.example").unwrap());
        thread::sleep(Duration::from_millis(200));
        assert!(w.poll().is_none(), "stale first result must be discarded");
    }

    #[test]
    fn errors_are_reported_and_cancel_discards() {
        let src: ClipboardSource = Box::new(|| Ok("not a url".into()));
        let mut w = QrWorker::spawn(src, Box::new(|| {}));
        w.request();
        let r = wait(&mut w);
        assert_eq!(r.result.unwrap_err(), JobError::Clipboard(ClipboardError::NoUrl));

        let slow: ClipboardSource = Box::new(|| {
            thread::sleep(Duration::from_millis(100));
            Ok("https://x.example".into())
        });
        let mut w = QrWorker::spawn(slow, Box::new(|| {}));
        w.request();
        w.cancel();
        thread::sleep(Duration::from_millis(250));
        assert!(w.poll().is_none());
    }

    #[test]
    fn capacity_error_propagates() {
        let src: ClipboardSource = Box::new(|| Ok(format!("https://a.example/{}", "x".repeat(3000))));
        let mut w = QrWorker::spawn(src, Box::new(|| {}));
        w.request();
        assert_eq!(wait(&mut w).result.unwrap_err(), JobError::Qr(QrError::TooLong));
    }
}
