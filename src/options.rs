//! Settings for one crash test, independent of how they were entered.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use crate::context::text;
use crate::sandbox::Limits;

#[derive(Debug, Clone)]
pub struct Options {
    /// Program and arguments; never empty.
    pub command: Vec<OsString>,
    /// Directory to copy; the current one if missing.
    pub dir: Option<PathBuf>,
    pub only: Vec<String>,
    pub skip: Vec<String>,
    pub verify: Option<String>,
    pub ignore: Vec<String>,
    pub exclude: Vec<String>,
    pub stdin: Option<PathBuf>,
    pub expect_exit: i32,
    pub timeout: Duration,
    /// How many moments to kill the command at.
    pub kills: u32,
    /// Exact moments instead of spread ones; used by reproduce commands.
    pub kill_at: Vec<Duration>,
    pub keep: bool,
    /// Accept arguments that name the original directory.
    pub allow_outside: bool,
    pub limits: Limits,
}

impl Options {
    pub fn new(command: Vec<OsString>) -> Self {
        Options {
            command,
            dir: None,
            only: Vec::new(),
            skip: Vec::new(),
            verify: None,
            ignore: Vec::new(),
            exclude: Vec::new(),
            stdin: None,
            expect_exit: 0,
            timeout: Duration::from_secs(60),
            kills: 8,
            kill_at: Vec::new(),
            keep: false,
            allow_outside: false,
            limits: Limits { bytes: 500_000_000, entries: 50_000 },
        }
    }

    pub fn command_text(&self) -> Vec<String> {
        text(&self.command)
    }

    /// The options that change what a run means, for reproduce commands.
    pub fn shared_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        let mut push = |name: &str, value: String| {
            args.push(name.to_owned());
            args.push(value);
        };
        if let Some(dir) = &self.dir {
            push("--dir", dir.display().to_string());
        }
        if let Some(verify) = &self.verify {
            push("--verify", verify.clone());
        }
        for pattern in &self.ignore {
            push("--ignore", pattern.clone());
        }
        for pattern in &self.exclude {
            push("--exclude", pattern.clone());
        }
        if let Some(stdin) = &self.stdin {
            push("--stdin", stdin.display().to_string());
        }
        if self.expect_exit != 0 {
            push("--expect-exit", self.expect_exit.to_string());
        }
        if self.allow_outside {
            args.push("--allow-outside".to_owned());
        }
        args
    }
}
