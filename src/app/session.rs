//! One run of an app: start, ready, in use, asked to stop.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::process::{App, Asked};
use super::ready::{Ready, Stamp, port_is_open, stamp};
use crate::context::describe_exit;
use crate::crash::{self, printable};
use crate::error::{Error, Result};
use crate::interrupt;
use crate::runner::{Exit, Finished};

#[derive(Debug)]
pub struct Session {
    pub app: App,
    ready: Ready,
    /// The file to wait for, and how it was before the start.
    file: Option<(PathBuf, Stamp)>,
}

/// How the start went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Ready after this time; the text says what was seen, e.g. the title of the window.
    Ready(Duration, String),
    Ended(Exit),
    /// With the titles of the windows that were open by then.
    TimedOut(Vec<String>),
}

/// How an app ended after it was asked to.
#[derive(Debug, Clone)]
pub struct Stop {
    pub asked: Asked,
    pub took: Duration,
    pub end: End,
    /// Titles of the windows that were open at the end, e.g. one that asks something.
    pub windows: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Clean,
    /// Why it looks like a crash.
    Crashed(String),
    /// The app ended, but these processes that it had started went on.
    Left(Vec<String>),
    /// These processes were still running when the time was up.
    Deaf(Vec<String>),
}

/// How long a window has to stay open, so that a splash screen does not count, and how long
/// an app is left alone after it is ready.
const STEADY: Duration = Duration::from_millis(400);

/// How much longer than the app itself its helpers may run. Most of them only notice that
/// the app has gone.
const GRACE: Duration = Duration::from_secs(3);

impl Session {
    pub fn new(app: App, ready: &Ready, file: Option<(PathBuf, Stamp)>) -> Self {
        Session { app, ready: ready.clone(), file }
    }

    /// When the app was started.
    pub fn started(&self) -> Instant {
        self.app.started()
    }

    /// Everything it has printed, as a finished run.
    pub fn finished(&self, exit: Exit) -> Finished {
        let (stdout, stderr) = self.app.output();
        Finished { exit, duration: self.app.elapsed(), stdout, stderr }
    }

    /// What shows that the app is ready right now.
    fn sign(&self) -> Option<String> {
        match &self.ready {
            Ready::Port(port) => port_is_open(*port).then(|| format!("port {port} open")),
            Ready::Window(wanted) => {
                let window = self.app.windows().into_iter().find(|window| match wanted {
                    Some(text) => window.title.contains(text),
                    None => !window.title.is_empty() && !window.dialog,
                })?;
                Some(format!("window \"{}\"", printable(&window.title, 60)))
            }
            Ready::File(name) => {
                let (path, before) = self.file.as_ref()?;
                let now = stamp(path);
                (now.is_some() && now != *before).then(|| format!("{name} written"))
            }
            Ready::Text(words) => {
                let (stdout, stderr) = self.app.output();
                [stdout, stderr]
                    .iter()
                    .any(|text| String::from_utf8_lossy(text).contains(words))
                    .then(|| format!("\"{}\" printed", printable(words, 60)))
            }
        }
    }

    pub fn until_ready(&mut self, patience: Duration) -> Result<Start> {
        let mut since: Option<Instant> = None;
        loop {
            if interrupt::requested() {
                return Err(Error::Interrupted);
            }
            // Asked before the sign: an app that prints its text and ends is not ready.
            let ended = self.app.exit()?;
            let sign = self.sign();
            if let Some(exit) = ended {
                // A launcher may end while the app itself goes on.
                if self.app.running().is_empty() {
                    return Ok(Start::Ended(exit));
                }
            }
            match sign {
                Some(sign) => {
                    let first = *since.get_or_insert_with(Instant::now);
                    let steady = if matches!(self.ready, Ready::Window(_)) { STEADY } else { Duration::ZERO };
                    if first.elapsed() >= steady {
                        return Ok(Start::Ready(self.app.elapsed().saturating_sub(first.elapsed()), sign));
                    }
                }
                None => since = None,
            }
            if self.app.elapsed() >= patience {
                return Ok(Start::TimedOut(self.titles()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Gives the app a moment to finish what it does right after its start. `false` if it
    /// ended in that time.
    pub fn settle(&mut self) -> Result<bool> {
        let until = Instant::now() + STEADY;
        while Instant::now() < until {
            if interrupt::requested() {
                return Err(Error::Interrupted);
            }
            if self.has_ended()? {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(true)
    }

    pub fn has_ended(&mut self) -> Result<bool> {
        Ok(self.app.exit()?.is_some() && self.app.running().is_empty())
    }

    /// Asks the app to close, as a user would, and ends by force what is left afterwards.
    pub fn stop(mut self, patience: Duration) -> Result<Stop> {
        let printed = self.app.output().1.len();
        let begun = Instant::now();
        let asked = self.app.ask_to_stop()?;
        let mut ended: Option<Instant> = None;
        let mut pause = Duration::from_millis(2);
        let end = loop {
            if interrupt::requested() {
                return Err(Error::Interrupted);
            }
            let exit = self.app.exit()?;
            let running = self.app.running();
            if let Some(exit) = exit
                && running.is_empty()
            {
                let stderr = self.app.output().1.split_off(printed);
                break match crash_sign(exit, stderr) {
                    Some(sign) => End::Crashed(sign),
                    None => End::Clean,
                };
            }
            if exit.is_some() && ended.get_or_insert_with(Instant::now).elapsed() >= GRACE.min(patience) {
                break End::Left(running);
            }
            if begun.elapsed() >= patience || asked == Asked::Impossible {
                break End::Deaf(running);
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        };
        let took = begun.elapsed();
        let windows = self.titles();
        self.app.kill()?;
        Ok(Stop { asked, took, end, windows })
    }

    fn titles(&self) -> Vec<String> {
        self.app.windows().into_iter().map(|window| window.title).filter(|title| !title.is_empty()).collect()
    }

    pub fn stderr_tail(&self, lines: usize) -> Vec<String> {
        crash::stderr_tail(&self.finished(Exit::Killed), lines)
    }
}

/// Did the end look like a crash? Python reports Ctrl-C like an error, which it is not.
fn crash_sign(exit: Exit, stderr: Vec<u8>) -> Option<String> {
    let asked = String::from_utf8_lossy(&stderr).lines().any(|line| line.starts_with("KeyboardInterrupt"));
    let run = Finished { exit, duration: Duration::ZERO, stdout: Vec::new(), stderr };
    if asked { None } else { crash::signature(&run) }
}

impl Start {
    /// What went wrong, unless it is ready.
    pub fn problem(&self, ready: &Ready) -> Option<String> {
        match self {
            Start::Ready(..) => None,
            Start::Ended(exit) => Some(format!("{} before it was ready", describe_exit(*exit))),
            Start::TimedOut(windows) => {
                let mut text = format!("is not ready in time: {}", ready.missing());
                if !windows.is_empty() {
                    let titles: Vec<String> =
                        windows.iter().map(|title| format!("\"{}\"", printable(title, 60))).collect();
                    text += &format!("; open: {}", titles.join(", "));
                }
                Some(text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_to_ctrl_c_is_not_a_crash() {
        let trace = |last: &str| {
            format!("Traceback (most recent call last):\n  File \"a.py\"\n{last}\n").into_bytes()
        };
        assert_eq!(crash_sign(Exit::Code(1), trace("KeyboardInterrupt")), None);
        assert!(crash_sign(Exit::Code(1), trace("OSError: no")).is_some());
        assert_eq!(crash_sign(Exit::Code(130), Vec::new()), None);
    }
}
