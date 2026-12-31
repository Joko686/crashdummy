//! One line on stderr that shows what is going on. Only used on a terminal.

use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::terminal::platform;
use super::text::width;
use crate::engine::Observer;
use crate::model::BaselineReport;
use crate::scenario::Info;

pub struct Progress {
    /// What is being done right now.
    label: Arc<Mutex<String>>,
    stop: Option<Sender<()>>,
    ticker: Option<JoinHandle<()>>,
}

impl Progress {
    /// Starts drawing. Dropping it, also after Ctrl-C, wipes the line.
    pub fn start() -> Self {
        let label = Arc::new(Mutex::new("copying the directory".to_owned()));
        if !platform::enable_escapes(&io::stderr()) {
            return Progress { label, stop: None, ticker: None };
        }
        let (stop, stopped) = channel();
        let shown = Arc::clone(&label);
        let ticker = std::thread::spawn(move || {
            let started = Instant::now();
            let limit = platform::width().unwrap_or(80).saturating_sub(1);
            loop {
                let label = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
                let line = format!("{:>4} s  {label}", started.elapsed().as_secs());
                if width(&line) <= limit {
                    // One write per frame, so that nothing flickers.
                    let _ = io::stderr().write_all(format!("\r\u{1b}[2m{line}\u{1b}[0m\u{1b}[K").as_bytes());
                }
                match stopped.recv_timeout(Duration::from_millis(200)) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
            }
            let _ = io::stderr().write_all(b"\r\x1b[K");
        });
        Progress { label, stop: Some(stop), ticker: Some(ticker) }
    }

    fn show(&self, text: String) {
        *self.label.lock().unwrap_or_else(PoisonError::into_inner) = text;
    }
}

impl Observer for Progress {
    fn started(&self, _command: &[String], _workspace: &Path) {
        self.show("normal runs, to know what to expect".to_owned());
    }

    fn baseline_done(&self, _baseline: &BaselineReport) {
        self.show("starting the checks".to_owned());
    }

    fn check_started(&self, info: &Info, number: usize, total: usize) {
        self.show(format!("check {number} of {total}: {}", info.title));
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(ticker) = self.ticker.take() {
            let _ = ticker.join();
        }
    }
}
