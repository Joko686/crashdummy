//! `--progress json`: one JSON object per line on stderr, for programs that start
//! crashdummy and show what it does. Described in `docs/json.md`.

use std::cell::Cell;
use std::io::{self, Write};

use serde::Serialize;

use super::verdict;
use crate::engine::Observer;
use crate::model::{CheckReport, Report, Verdict};
use crate::scenario::Info;

/// The name of the whole test in its first and last line; the steps are named after the
/// checks.
const WHOLE: &str = "test";

#[derive(Debug, Serialize)]
struct Event<'a> {
    event: &'static str,
    name: &'a str,
    /// Finished checks.
    done: usize,
    total: usize,
    message: &'a str,
    /// How a check ended; only in the line for its end.
    #[serde(skip_serializing_if = "Option::is_none")]
    verdict: Option<Verdict>,
}

/// Writes the lines. A reader that went away is not an error: the report still matters.
#[derive(Debug, Default)]
pub struct Events {
    done: Cell<usize>,
    total: Cell<usize>,
}

impl Events {
    fn send(&self, event: &'static str, name: &str, message: &str) {
        self.write(event, name, message, None);
    }

    fn write(&self, event: &'static str, name: &str, message: &str, verdict: Option<Verdict>) {
        let (done, total) = (self.done.get(), self.total.get());
        let event = Event { event, name, done, total, message, verdict };
        if let Ok(line) = serde_json::to_string(&event) {
            // One write per line, so that lines of other threads cannot get in between.
            let _ = io::stderr().write_all((line + "\n").as_bytes());
        }
    }
}

impl Observer for Events {
    fn started(&self, command: &[String], total: usize) {
        self.total.set(total);
        self.send("started", WHOLE, &crate::quote::line(command));
        self.send("step", "baseline", "normal runs, to know what to expect");
    }

    fn check_started(&self, info: &Info, number: usize, _total: usize) {
        self.done.set(number - 1);
        self.send("step", info.id, info.title);
    }

    fn check_done(&self, check: &CheckReport) {
        self.done.set(self.done.get() + 1);
        self.write("step", check.id, &check.summary, Some(check.verdict));
    }

    fn control_started(&self) {
        self.done.set(self.total.get());
        self.send("step", "control", "one more normal run, to see that nothing changed meanwhile");
    }

    fn finished(&self, report: &Report) {
        self.send("finished", WHOLE, &verdict(report));
    }
}
