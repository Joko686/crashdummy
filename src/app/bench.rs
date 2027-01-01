//! What the checks of apps work with: the place, the protection, and complete runs.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::data::{self, Original};
use super::guard::Guard;
use super::options::AppOptions;
use super::place::{Image, Place, real_folders};
use super::process::{self, App, Launch};
use super::ready::{Ready, port_is_open, stamp};
use super::session::{Session, Start, Stop};
use super::watch::Snapshot;
use crate::context::{self, shell_complaint};
use crate::error::{Error, Result};
use crate::interrupt;
use crate::options::Options;
use crate::resolve::resolve_program;
use crate::runner::{Exit, Finished, RunSpec};
use crate::sandbox::Workspace;

#[derive(Debug)]
pub struct Bench<'a> {
    pub options: &'a Options,
    pub app: &'a AppOptions,
    space: &'a Workspace,
    guard: Guard,
    pub place: Place,
    /// Before the app was ever started, with the copies from `--data`.
    pub unused: Image,
    /// The same without them.
    pub blank: Image,
    originals: Vec<Original>,
    /// Things worth telling the user about the copies.
    pub notes: Vec<String>,
    runs: Cell<u32>,
    images: Cell<u32>,
}

/// What is done with the app in a normal run.
#[derive(Debug, Clone, Copy)]
pub struct With {
    /// Use it, as told by `--use`.
    pub exercise: bool,
    /// Check the result, as told by `--verify`.
    pub verify: bool,
}

impl With {
    pub const EVERYTHING: With = With { exercise: true, verify: true };
    pub const NOTHING: With = With { exercise: false, verify: false };
}

/// A run without any disturbance.
#[derive(Debug)]
pub struct Cycle {
    pub start: Start,
    /// What went wrong after the start, e.g. the complaint of the `--verify` command.
    trouble: Option<String>,
    /// Missing if the app was not running any more.
    pub stop: Option<Stop>,
    pub stderr: Vec<String>,
    /// What it had printed when it was asked to stop.
    pub output: Finished,
    /// How long the `--use` command took.
    pub use_time: Duration,
    /// The files that changed until it was ready, while it was used, and while it stopped.
    pub changes: [Vec<PathBuf>; 3],
}

impl Cycle {
    /// What is wrong, to go after "the app". How it stopped is the business of a check.
    pub fn problem(&self, app: &AppOptions) -> Option<String> {
        self.start.problem(&app.ready).or_else(|| self.trouble.clone())
    }
}

impl<'a> Bench<'a> {
    pub fn new(options: &'a Options, app: &'a AppOptions, space: &'a Workspace) -> Result<Self> {
        if let Ready::Port(port) = app.ready
            && port_is_open(port)
        {
            return Err(Error::msg(format!(
                "port {port} is already in use, so it would not show when the app is ready\n\
                 end the program that uses it, or let the app use another port"
            )));
        }
        // The same name as the sandboxes of commands, so that messages get shortened as well.
        let outer = space.root().join("t0000");
        let mut real = real_folders();
        real.push(space.source().to_owned());
        let guard = Guard::new(&outer, &real)?;
        let blank = Image::unused(space.seed(), space.root().join("blank"))?;
        let unused = Image::unused(space.seed(), space.root().join("home"))?;
        let mut notes = Vec::new();
        let bring = |path: &PathBuf| data::bring(path, &unused.home, options, &mut notes);
        let originals = app.data.iter().map(bring).collect::<Result<Vec<_>>>()?;
        Ok(Bench {
            options,
            app,
            space,
            guard,
            place: Place::new(&outer, space.leaf()),
            unused,
            blank,
            originals,
            notes,
            runs: Cell::new(0),
            images: Cell::new(0),
        })
    }

    pub fn runs(&self) -> u32 {
        self.runs.get()
    }

    /// Keeps the files as they are now.
    pub fn save(&self) -> Result<Image> {
        let number = self.images.get();
        self.images.set(number + 1);
        self.place.save(&self.space.root().join(format!("image-{number}")))
    }

    /// For copies of files that a bundle needs.
    pub fn scratch(&self) -> &Path {
        self.space.root()
    }

    /// To be called after every run that the app was part of.
    pub fn check(&self) -> Result<()> {
        self.guard.check()
    }

    /// `Err` if the user's own settings are not exactly as they were.
    pub fn check_originals(&self) -> Result<()> {
        self.originals.iter().try_for_each(Original::check)
    }

    /// Starts the app with the files that are in place.
    pub fn start(&self, place: &Place) -> Result<Session> {
        if let Ready::Port(port) = self.app.ready {
            wait_until_free(port)?;
        }
        let path = self.program(place)?;
        process::refuse_if_open(&path, self.runs.get() > 0)?;
        self.launch(place, path)
    }

    /// Starts it again while it is running.
    pub fn start_another(&self, place: &Place) -> Result<Session> {
        self.launch(place, self.program(place)?)
    }

    fn program(&self, place: &Place) -> Result<PathBuf> {
        let name = self.options.command[0].to_string_lossy();
        resolve_program(&name, &place.work).ok_or_else(|| Error::msg(format!("command not found: {name}")))
    }

    fn launch(&self, place: &Place, path: PathBuf) -> Result<Session> {
        let launch = Launch {
            path,
            args: self.options.command[1..].to_vec(),
            dir: place.work.clone(),
            env: place.env(),
        };
        let file = self.app.ready.file(&place.work, &place.home).map(|path| {
            let before = stamp(&path);
            (path, before)
        });
        self.runs.set(self.runs.get() + 1);
        Ok(Session::new(App::start(&launch, &self.guard)?, &self.app.ready, file))
    }

    /// How a shell command of the user runs next to the app.
    pub fn shell_spec(&self, line: &str) -> RunSpec {
        context::shell_spec(line, &self.place.work, self.place.env(), self.options.timeout)
    }

    /// Runs one until its end. `Some` is a complaint.
    pub fn shell(&self, place: &Place, what: &str, line: &str) -> Result<Option<String>> {
        shell_complaint(what, line, &place.work, place.env(), self.options.timeout)
    }

    /// Starts the app, uses it and asks it to stop, with the files that are in place.
    pub fn cycle(&self, place: &Place, patience: Duration, with: With) -> Result<Cycle> {
        let snapshot = || Snapshot::take(place);
        let begin = snapshot();
        let mut session = self.start(place)?;
        let start = session.until_ready(patience)?;
        let mut trouble = None;
        let mut use_time = Duration::ZERO;
        let mut settled = None;
        if let Start::Ready(..) = start {
            if !session.settle()? {
                trouble = Some("ended by itself right after it was ready".to_owned());
            }
            settled = Some(snapshot());
            if let (None, true, Some(line)) = (&trouble, with.exercise, &self.app.exercise) {
                let begun = Instant::now();
                trouble = self.shell(place, "use", line)?;
                use_time = begun.elapsed();
            }
            if let (None, true, Some(line)) = (&trouble, with.verify, &self.options.verify) {
                trouble = self.shell(place, "verify", line)?;
            }
            if trouble.is_none() && session.has_ended()? {
                trouble = Some("ended by itself while it was used".to_owned());
            }
        }
        let settled = settled.unwrap_or_else(snapshot);
        let used = snapshot();
        let stderr = session.stderr_tail(5);
        let exit = session.app.exit()?.unwrap_or(Exit::Killed);
        let output = session.finished(exit);
        let stop = if session.has_ended()? {
            session.app.kill()?;
            None
        } else {
            Some(session.stop(self.app.stop_timeout)?)
        };
        self.guard.check()?;
        let changes = [begin.changes(&settled), settled.changes(&used), used.changes(&snapshot())];
        Ok(Cycle { start, trouble, stop, stderr, output, use_time, changes })
    }
}

/// The port of the last run may take a moment to become free.
fn wait_until_free(port: u16) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while port_is_open(port) {
        if interrupt::requested() {
            return Err(Error::Interrupted);
        }
        if Instant::now() >= deadline {
            return Err(Error::msg(format!("port {port} is in use, although the app has ended")));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
