//! Settings for one crash test, independent of how they were entered.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use crate::app::options::AppOptions;
use crate::context::text;
use crate::evidence::Evidence;
use crate::model::Finding;
use crate::quote;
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
    /// The command is a program that keeps running.
    pub app: Option<AppOptions>,
    /// Where to write a folder per finding.
    pub bundle: Option<PathBuf>,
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
            app: None,
            bundle: None,
        }
    }

    pub fn command_text(&self) -> Vec<String> {
        text(&self.command)
    }

    /// The options that change what a run means, for reproduce commands.
    pub fn shared_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        let mut push = |name: &str, value: String| {
            // `--ignore -x` would be read as two options.
            if value.starts_with('-') {
                args.push(format!("{name}={value}"));
            } else {
                args.push(name.to_owned());
                args.push(value);
            }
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
        if let Some(app) = &self.app {
            push("--ready", app.ready.to_string());
            if let Some(line) = &app.exercise {
                push("--use", line.clone());
            }
            if app.stop_timeout != crate::app::options::STOP_TIMEOUT {
                push("--stop-timeout", app.stop_timeout.as_secs().to_string());
            }
        }
        let normal = Options::new(Vec::new());
        if self.timeout != normal.timeout {
            push("--timeout", self.timeout.as_secs().to_string());
        }
        if self.limits.bytes != normal.limits.bytes {
            push("--max-copy-mb", (self.limits.bytes / 1_000_000).to_string());
        }
        if self.allow_outside {
            args.push("--allow-outside".to_owned());
        }
        args
    }

    /// `crashdummy --only <id> <extra> <the user's options> -- <command>`
    pub fn reproduce(&self, id: &str, extra: &[&str]) -> String {
        let mut words = vec!["crashdummy".to_owned(), "--only".to_owned(), id.to_owned()];
        words.extend(extra.iter().map(|&word| word.to_owned()));
        words.extend(self.shared_args());
        words.push("--".to_owned());
        words.extend(self.command_text());
        quote::line(words)
    }

    /// A finding with a reproduce command.
    pub fn finding(
        &self,
        id: &str,
        extra: &[&str],
        summary: impl Into<String>,
        details: Vec<String>,
    ) -> Finding {
        let evidence = self.bundle.is_some().then(|| Evidence {
            check: id.to_owned(),
            args: extra.iter().map(|&word| word.to_owned()).collect(),
            ..Evidence::default()
        });
        Finding { summary: summary.into(), details, reproduce: self.reproduce(id, extra), evidence }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reproduce_commands_keep_what_matters() {
        let mut options = Options::new(vec!["x".into()]);
        assert_eq!(options.shared_args(), [""; 0]);
        options.ignore = vec!["-x".to_owned(), "*.log".to_owned()];
        options.timeout = Duration::from_secs(120);
        options.limits.bytes = 1_000_000_000;
        let expected = ["--ignore=-x", "--ignore", "*.log", "--timeout", "120", "--max-copy-mb", "1000"];
        assert_eq!(options.shared_args(), expected);
    }
}
