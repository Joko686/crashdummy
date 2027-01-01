//! What the checks of apps work with: the place, the protection, and complete runs.

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::guard::Guard;
use super::options::AppOptions;
use super::place::{Image, Place, real_folders};
use super::process::{App, Launch};
use super::ready::{Ready, port_is_open, stamp_before};
use super::session::{Session, Start, Stop};
use crate::context::shell_complaint;
use crate::error::{Error, Result};
use crate::interrupt;
use crate::options::Options;
use crate::resolve::resolve_program;
use crate::sandbox::Workspace;

#[derive(Debug)]
pub struct Bench<'a> {
    pub options: &'a Options,
    pub app: &'a AppOptions,
    space: &'a Workspace,
    guard: Guard,
    pub place: Place,
    /// Before the app was ever started.
    pub unused: Image,
    runs: Cell<u32>,
    images: Cell<u32>,
}

/// A run without any disturbance.
#[derive(Debug)]
pub struct Cycle {
    pub start: Start,
    /// What went wrong after the start, e.g. the complaint of the `--verify` command.
    pub problem: Option<String>,
    /// Missing if the app was not running any more.
    pub stop: Option<Stop>,
    pub stderr: Vec<String>,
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
        let unused = Image::unused(space.seed(), space.root().join("home"))?;
        Ok(Bench {
            options,
            app,
            space,
            guard,
            place: Place::new(&outer, space.leaf()),
            unused,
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

    /// Starts the app with the files that are in place.
    pub fn start(&self) -> Result<Session> {
        let place = &self.place;
        let name = self.options.command[0].to_string_lossy();
        let path = resolve_program(&name, &place.work)
            .ok_or_else(|| Error::msg(format!("command not found: {name}")))?;
        if let Ready::Port(port) = self.app.ready {
            wait_until_free(port)?;
        }
        let launch = Launch {
            path,
            args: self.options.command[1..].to_vec(),
            dir: place.work.clone(),
            env: place.env(),
        };
        let file = self.app.ready.file(&place.work, &place.home).map(|path| {
            let before = stamp_before(&path);
            (path, before)
        });
        self.runs.set(self.runs.get() + 1);
        Ok(Session::new(App::start(&launch, &self.guard)?, &self.app.ready, file))
    }

    /// Runs a shell command of the user next to the app. `Some` is a complaint.
    pub fn shell(&self, what: &str, line: &str) -> Result<Option<String>> {
        shell_complaint(what, line, &self.place.work, self.place.env(), self.options.timeout)
    }

    /// Starts the app, uses it and asks it to stop, with the files that are in place.
    pub fn cycle(&self, patience: Duration) -> Result<Cycle> {
        let mut session = self.start()?;
        let start = session.until_ready(patience)?;
        let mut problem = None;
        if let Start::Ready(..) = start {
            if !session.settle()? {
                problem = Some("ended by itself right after it was ready".to_owned());
            }
            for (what, line) in [("use", &self.app.exercise), ("verify", &self.options.verify)] {
                if let (None, Some(line)) = (&problem, line) {
                    problem = self.shell(what, line)?;
                }
            }
            if problem.is_none() && session.has_ended()? {
                problem = Some("ended by itself while it was used".to_owned());
            }
        }
        let stderr = session.stderr_tail(5);
        let stop = if session.has_ended()? {
            session.app.kill()?;
            None
        } else {
            Some(session.stop(self.app.stop_timeout)?)
        };
        self.guard.check()?;
        Ok(Cycle { start, problem, stop, stderr })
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
