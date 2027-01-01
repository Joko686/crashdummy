//! What a scenario works with: fresh sandboxes, baseline run settings, and a judge
//! that compares a finished run with the baseline.

use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::baseline::Baseline;
use crate::crash;
use crate::error::{Error, Result};
use crate::evidence::Evidence;
use crate::model::Finding;
use crate::options::Options;
use crate::outside::GIT_LOCATION;
use crate::pty;
use crate::quote;
use crate::resolve::resolve_program;
use crate::runner::{self, Env, Exit, Finished, Program, RunSpec, Running, Stdin, Stdout};
use crate::sandbox::{Sandbox, Workspace};
use crate::tree::{Diff, Normaliser, Tree};

/// Starts runs under the user's options. Exists before the baseline does.
#[derive(Debug)]
pub struct Lab<'a> {
    pub options: &'a Options,
    pub space: &'a Workspace,
    runs: Cell<u32>,
}

/// Everything a scenario may use.
#[derive(Debug)]
pub struct Context<'a> {
    lab: &'a Lab<'a>,
    pub baseline: &'a Baseline,
}

/// How a run compares with the baseline.
#[derive(Debug, Clone)]
pub struct Judgement {
    /// The run ended with the same exit code as the baseline.
    pub exit_ok: bool,
    pub exit: Exit,
    pub crash: Option<String>,
    pub diff: Diff,
    /// The complaint of the `--verify` command, if there is one and it failed.
    pub verify: Option<String>,
}

impl<'a> Lab<'a> {
    pub fn new(options: &'a Options, space: &'a Workspace) -> Self {
        Lab { options, space, runs: Cell::new(0) }
    }

    /// The command exactly as in the baseline, in this sandbox.
    pub fn spec(&self, sandbox: &Sandbox) -> Result<RunSpec> {
        let name = &self.options.command[0];
        let path = resolve_program(&name.to_string_lossy(), &sandbox.work)
            .ok_or_else(|| Error::msg(format!("command not found: {}", name.to_string_lossy())))?;
        Ok(RunSpec {
            program: Program::Direct { path, args: self.options.command[1..].to_vec() },
            dir: sandbox.work.clone(),
            env: self.env(sandbox),
            stdin: self.options.stdin.clone().map_or(Stdin::Null, Stdin::File),
            stdout: Stdout::Capture,
            kill_after: None,
            timeout: self.options.timeout,
        })
    }

    fn env(&self, sandbox: &Sandbox) -> Env {
        let mut env = Env::default();
        for name in ["TMPDIR", "TEMP", "TMP"] {
            env.set(name, &sandbox.tmp);
        }
        // Shells update `PWD` only for themselves; a stale one points to the original.
        env.set("PWD", &sandbox.work);
        env.remove("OLDPWD");
        if !self.options.allow_outside {
            for name in GIT_LOCATION {
                env.remove(name);
            }
        }
        env
    }

    pub fn run(&self, spec: &RunSpec) -> Result<Finished> {
        self.spawn(spec)?.wait()
    }

    pub fn spawn(&self, spec: &RunSpec) -> Result<Running> {
        self.runs.set(self.runs.get() + 1);
        runner::spawn(spec)
    }

    /// Like [`run`](Self::run), but the output goes to a terminal instead of pipes.
    pub fn run_in_terminal(&self, spec: &RunSpec) -> Result<Finished> {
        self.runs.set(self.runs.get() + 1);
        pty::run(spec)
    }

    pub fn runs(&self) -> u32 {
        self.runs.get()
    }

    pub fn tree(&self, sandbox: &Sandbox) -> Result<Tree> {
        Tree::read(sandbox, &self.options.ignore)
    }

    /// Runs the `--verify` command in the sandbox. Returns its complaint if it fails.
    pub fn verify(&self, sandbox: &Sandbox) -> Result<Option<String>> {
        let Some(line) = &self.options.verify else {
            return Ok(None);
        };
        let run = runner::run(&RunSpec {
            program: Program::Shell(line.clone()),
            dir: sandbox.work.clone(),
            env: self.env(sandbox),
            stdin: Stdin::Null,
            stdout: Stdout::Capture,
            kill_after: None,
            timeout: self.options.timeout,
        })?;
        if run.exit == Exit::Code(0) {
            return Ok(None);
        }
        let said = [&run.stderr, &run.stdout]
            .into_iter()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .find_map(|text| text.lines().rfind(|l| !l.trim().is_empty()).map(str::to_owned));
        let exit = describe_exit(run.exit);
        Ok(Some(match said {
            Some(line) => format!("verify command {exit}: {}", crash::printable(&line, 120)),
            None => format!("verify command {exit}"),
        }))
    }
}

impl<'a> Context<'a> {
    pub fn new(lab: &'a Lab<'a>, baseline: &'a Baseline) -> Self {
        Context { lab, baseline }
    }

    pub fn options(&self) -> &Options {
        self.lab.options
    }

    /// The directory that holds the sandboxes.
    pub fn scratch(&self) -> &Path {
        self.lab.space.root()
    }

    /// A fresh copy of the working directory, as before the first run.
    pub fn sandbox(&self) -> Result<Sandbox> {
        self.lab.space.sandbox()
    }

    /// The same, but the working directory is `<temp>/<relative>`, e.g. `a dir/ü`.
    pub fn sandbox_at(&self, relative: &Path) -> Result<Sandbox> {
        self.lab.space.sandbox_at(relative)
    }

    /// Frees the disk space of a sandbox that is no longer needed.
    pub fn discard(&self, sandbox: &Sandbox) {
        self.lab.space.discard(sandbox);
    }

    /// The command with baseline conditions and a timeout derived from its normal speed.
    pub fn spec(&self, sandbox: &Sandbox) -> Result<RunSpec> {
        let mut spec = self.lab.spec(sandbox)?;
        let patient = (self.baseline.duration * 10).max(Duration::from_secs(10));
        spec.timeout = patient.min(self.options().timeout);
        Ok(spec)
    }

    pub fn run(&self, spec: &RunSpec) -> Result<Finished> {
        self.lab.run(spec)
    }

    /// With stdout and stderr on a terminal. Everything printed is in `stdout`.
    pub fn run_in_terminal(&self, spec: &RunSpec) -> Result<Finished> {
        self.lab.run_in_terminal(spec)
    }

    /// Starts without waiting, for scenarios that need several processes at once.
    pub fn spawn(&self, spec: &RunSpec) -> Result<Running> {
        self.lab.spawn(spec)
    }

    pub fn tree(&self, sandbox: &Sandbox) -> Result<Tree> {
        self.lab.tree(sandbox)
    }

    /// Runs the user's `--verify` command, if any. `Some` is a complaint.
    pub fn verify(&self, sandbox: &Sandbox) -> Result<Option<String>> {
        self.lab.verify(sandbox)
    }

    /// Compares the files in the sandbox with those after a clean run.
    pub fn diff(&self, sandbox: &Sandbox) -> Result<Diff> {
        let tree = self.tree(sandbox)?;
        let baseline = self.baseline;
        Ok(tree.diff(sandbox, &baseline.after, &baseline.reference, &baseline.volatile))
    }

    /// Why this run looks like a crash. If normal runs do too, only the exit code tells.
    pub fn crash(&self, run: &Finished) -> Option<String> {
        let normal = self.baseline.crashes && run.exit == Exit::Code(self.baseline.exit_code);
        if normal { None } else { crash::signature(run) }
    }

    /// Exit code, crash signs, files and `--verify`, all compared with the baseline.
    pub fn judge(&self, sandbox: &Sandbox, run: &Finished) -> Result<Judgement> {
        Ok(Judgement {
            exit_ok: run.exit == Exit::Code(self.baseline.exit_code),
            exit: run.exit,
            crash: self.crash(run),
            // Before `verify`, which may leave files of its own.
            diff: self.diff(sandbox)?,
            verify: self.verify(sandbox)?,
        })
    }

    /// The first line of stdout that is not as in normal runs. Nothing if normal runs do
    /// not agree about it, or if `--verify` decides what is correct.
    pub fn stdout_change(&self, sandbox: &Sandbox, run: &Finished) -> Option<String> {
        let want = self.baseline.stdout.as_ref()?;
        if self.options().verify.is_some() || run.stdout.len() >= runner::CAPTURE_LIMIT {
            return None;
        }
        let have = Normaliser::new(sandbox).apply(&run.stdout);
        if have == *want {
            return None;
        }
        let (have, want) = (String::from_utf8_lossy(&have), String::from_utf8_lossy(want));
        let (mut have, mut want) = (have.lines(), want.lines());
        for number in 1.. {
            let (found, expected) = (have.next(), want.next());
            if found == expected && found.is_some() {
                continue;
            }
            let shown = |line: Option<&str>| {
                line.map_or("nothing".to_owned(), |line| format!("\"{}\"", crash::printable(line, 60)))
            };
            return Some(match (found, expected) {
                (None, None) => "stdout ends differently".to_owned(),
                _ => format!("stdout line {number}: {} instead of {}", shown(found), shown(expected)),
            });
        }
        None
    }

    /// `crashdummy --only <id> <extra> <the user's options> -- <command>`
    pub fn reproduce(&self, id: &str, extra: &[&str]) -> String {
        let mut words = vec!["crashdummy".to_owned(), "--only".to_owned(), id.to_owned()];
        words.extend(extra.iter().map(|&word| word.to_owned()));
        words.extend(self.options().shared_args());
        words.push("--".to_owned());
        words.extend(self.options().command_text());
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
        let evidence = self.options().bundle.is_some().then(|| Evidence {
            check: id.to_owned(),
            args: extra.iter().map(|&word| word.to_owned()).collect(),
            ..Evidence::default()
        });
        Finding { summary: summary.into(), details, reproduce: self.reproduce(id, extra), evidence }
    }
}

impl Judgement {
    /// Same exit code, same files, no crash, and `--verify` is satisfied.
    pub fn is_clean(&self) -> bool {
        self.problem().is_none()
    }

    /// The most important complaint in one line.
    pub fn problem(&self) -> Option<String> {
        if self.exit == Exit::TimedOut {
            return Some(describe_exit(self.exit));
        }
        if let Some(crash) = &self.crash {
            return Some(crash.clone());
        }
        if !self.exit_ok {
            return Some(describe_exit(self.exit));
        }
        self.verify.clone().or_else(|| self.diff.headline())
    }
}

/// `exited with code 1`, `was killed by signal 11`, ...
pub fn describe_exit(exit: Exit) -> String {
    match exit {
        Exit::Code(code) if cfg!(windows) && !(-1..=0xFFFF).contains(&code) => {
            format!("exited with code 0x{:08X}", code as u32)
        }
        Exit::Code(code) => format!("exited with code {code}"),
        Exit::Signal(number) => format!("was ended by signal {number}"),
        Exit::Killed => "was killed".to_owned(),
        Exit::TimedOut => "did not finish in time".to_owned(),
    }
}

/// Lossy text of the arguments, for display and for the report.
pub fn text(args: &[OsString]) -> Vec<String> {
    args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
}

/// Shortens a duration for messages: `0.4 ms`, `120 ms`, `2.5 s`.
pub fn human(duration: Duration) -> String {
    let millis = duration.as_secs_f64() * 1000.0;
    if millis < 10.0 {
        format!("{millis:.1} ms")
    } else if millis < 1000.0 {
        format!("{millis:.0} ms")
    } else {
        format!("{:.1} s", millis / 1000.0)
    }
}

/// Absolute path of the directory that is tested.
pub fn source_dir(options: &Options) -> PathBuf {
    options.dir.clone().unwrap_or_else(|| PathBuf::from("."))
}
