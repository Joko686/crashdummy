//! Starts a command, watches it, and makes sure its whole process tree is gone
//! afterwards. This is the only module that starts or kills processes.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};
use crate::interrupt;

#[cfg(unix)]
#[path = "unix.rs"]
pub(crate) mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
pub(crate) mod platform;

/// Only this much of each output stream is kept; the rest is read and dropped.
pub const CAPTURE_LIMIT: usize = 1 << 20;

#[derive(Debug, Clone)]
pub enum Program {
    /// A resolved executable with its arguments.
    Direct { path: PathBuf, args: Vec<OsString> },
    /// A line for `sh -c` or `cmd /C`, used by `--verify`.
    Shell(String),
}

#[derive(Debug, Clone)]
pub enum Stdin {
    /// The null device: reads return end-of-file at once.
    Null,
    File(PathBuf),
    /// Unix: descriptor 0 does not exist. Windows: a pipe whose other end is closed.
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stdout {
    Capture,
    /// Read this many bytes, then close the reading end, like `| head`.
    CloseAfter(usize),
}

/// The environment, relative to crashdummy's own.
#[derive(Debug, Clone, Default)]
pub struct Env {
    /// Start from an empty environment instead of the inherited one.
    pub clear: bool,
    pub remove: Vec<OsString>,
    pub set: Vec<(OsString, OsString)>,
}

impl Env {
    /// Sets a variable, replacing an earlier value set through this method.
    pub fn set(&mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) {
        let name = name.as_ref();
        self.set.retain(|(known, _)| known != name);
        self.set.push((name.to_owned(), value.as_ref().to_owned()));
    }

    pub fn remove(&mut self, name: impl AsRef<OsStr>) {
        let name = name.as_ref();
        self.set.retain(|(known, _)| known != name);
        self.remove.push(name.to_owned());
    }
}

/// Everything about one run. Get a ready-made one from `Context::spec` and change it.
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub program: Program,
    pub dir: PathBuf,
    pub env: Env,
    pub stdin: Stdin,
    pub stdout: Stdout,
    /// Kill the process tree this long after the start, if it is still running.
    pub kill_after: Option<Duration>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    /// Ended by a signal that crashdummy did not send (Unix only).
    Signal(i32),
    /// Killed by crashdummy on purpose.
    Killed,
    /// Killed by crashdummy because it ran past `RunSpec::timeout`.
    TimedOut,
}

#[derive(Debug, Clone)]
pub struct Finished {
    pub exit: Exit,
    pub duration: Duration,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// A process tree that is currently running. Dropping it kills the tree.
#[derive(Debug)]
pub struct Running {
    child: Child,
    tree: platform::Tree,
    started: Instant,
    kill_after: Option<Duration>,
    timeout: Duration,
    stdout: Capture,
    stderr: Capture,
    done: bool,
}

/// How long to watch for the right moment without a pause; it keeps one core busy.
const EAGER: Duration = Duration::from_secs(5);

/// Runs to completion (or to the planned kill, or to the timeout).
pub fn run(spec: &RunSpec) -> Result<Finished> {
    spawn(spec)?.wait()
}

pub fn spawn(spec: &RunSpec) -> Result<Running> {
    let mut command = match &spec.program {
        Program::Direct { path, args } => {
            let mut command = Command::new(path);
            command.args(args);
            command
        }
        Program::Shell(line) => platform::shell(line),
    };
    command.current_dir(&spec.dir);
    if spec.env.clear {
        command.env_clear();
    }
    for name in &spec.env.remove {
        command.env_remove(name);
    }
    command.envs(spec.env.set.iter().map(|(name, value)| (name, value)));
    command.stdin(match &spec.stdin {
        Stdin::Null => Stdio::null(),
        Stdin::File(path) => std::fs::File::open(path).map_err(|e| Error::io("open", path, &e))?.into(),
        Stdin::Closed => Stdio::piped(),
    });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    platform::prepare(&mut command, matches!(spec.stdin, Stdin::Closed));

    let (mut child, tree) = platform::start(&mut command)
        .map_err(|e| Error::msg(format!("cannot start {}: {e}", describe(&spec.program))))?;
    let started = Instant::now();
    drop(child.stdin.take() as Option<ChildStdin>);
    // Closed here and not by the reading thread, which may start later than the command.
    let stdout: Option<ChildStdout> = child.stdout.take().filter(|_| spec.stdout != Stdout::CloseAfter(0));
    let stderr: Option<ChildStderr> = child.stderr.take();
    let stop_after = match spec.stdout {
        Stdout::Capture => None,
        Stdout::CloseAfter(bytes) => Some(bytes),
    };
    Ok(Running {
        child,
        tree,
        started,
        kill_after: spec.kill_after,
        timeout: spec.timeout,
        stdout: Capture::start(stdout, stop_after),
        stderr: Capture::start(stderr, None),
        done: false,
    })
}

fn describe(program: &Program) -> String {
    match program {
        Program::Direct { path, .. } => path.display().to_string(),
        Program::Shell(line) => format!("shell command `{line}`"),
    }
}

impl Running {
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn wait(self) -> Result<Finished> {
        self.watch(None::<fn(Duration) -> bool>)
    }

    /// Like [`wait`](Self::wait), and kills the tree as soon as `kill` returns true.
    /// `kill` gets the time since the start. It is asked without a pause during the first
    /// seconds, because many writes take less than a millisecond, and then once per
    /// millisecond or less.
    pub fn wait_or_kill_when(self, kill: impl FnMut(Duration) -> bool) -> Result<Finished> {
        self.watch(Some(kill))
    }

    fn watch(mut self, mut kill: Option<impl FnMut(Duration) -> bool>) -> Result<Finished> {
        loop {
            if self.tree.has_exited(&mut self.child)? {
                let duration = self.elapsed();
                // Leftover children would keep writing into the sandbox.
                self.tree.kill(&mut self.child);
                let status = self.reap()?;
                return Ok(self.finish(platform::exit(status), duration));
            }
            if interrupt::requested() {
                self.kill();
                return Err(Error::Interrupted);
            }
            let elapsed = self.elapsed();
            let planned = self.kill_after.is_some_and(|at| elapsed >= at);
            if planned || kill.as_mut().is_some_and(|kill| kill(elapsed)) {
                self.kill();
                return Ok(self.finish(Exit::Killed, elapsed));
            }
            if elapsed >= self.timeout {
                self.kill();
                return Ok(self.finish(Exit::TimedOut, elapsed));
            }
            if kill.is_some() && elapsed < EAGER {
                std::thread::yield_now();
                continue;
            }
            let step = Duration::from_millis(if elapsed.as_secs() < 2 { 1 } else { 5 });
            let until_kill = self.kill_after.map_or(step, |at| at.saturating_sub(elapsed));
            std::thread::sleep(step.min(until_kill));
        }
    }

    fn reap(&mut self) -> Result<std::process::ExitStatus> {
        let status =
            self.child.wait().map_err(|e| Error::msg(format!("cannot wait for the command: {e}")))?;
        self.done = true;
        self.tree.wait_until_gone();
        Ok(status)
    }

    fn kill(&mut self) {
        self.tree.kill(&mut self.child);
        let _ = self.reap();
    }

    fn finish(&mut self, exit: Exit, duration: Duration) -> Finished {
        Finished { exit, duration, stdout: self.stdout.take(), stderr: self.stderr.take() }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.done {
            self.kill();
        }
    }
}

/// Reads a pipe on its own thread so that a chatty command never blocks.
#[derive(Debug)]
pub(crate) struct Capture {
    content: Arc<Mutex<Vec<u8>>>,
    finished: Receiver<()>,
}

impl Capture {
    pub(crate) fn start(pipe: Option<impl Read + Send + 'static>, stop_after: Option<usize>) -> Self {
        let content = Arc::new(Mutex::new(Vec::new()));
        let (sender, finished) = channel();
        if let Some(mut pipe) = pipe {
            let content = Arc::clone(&content);
            std::thread::spawn(move || {
                let mut left = stop_after.unwrap_or(usize::MAX);
                let mut buffer = [0; 8192];
                while left > 0 {
                    let want = left.min(buffer.len());
                    let Ok(count @ 1..) = pipe.read(&mut buffer[..want]) else {
                        break;
                    };
                    left -= count;
                    let mut content = lock(&content);
                    let room = CAPTURE_LIMIT.saturating_sub(content.len());
                    content.extend_from_slice(&buffer[..count.min(room)]);
                }
                drop(pipe);
                let _ = sender.send(());
            });
        }
        Capture { content, finished }
    }

    /// How much has arrived so far.
    #[cfg(windows)]
    pub(crate) fn len(&self) -> usize {
        lock(&self.content).len()
    }

    /// What has arrived so far. It stays there.
    pub(crate) fn peek(&self) -> Vec<u8> {
        lock(&self.content).clone()
    }

    /// Waits briefly for the end of the stream: a daemon that escaped may hold it open.
    pub(crate) fn take(&self) -> Vec<u8> {
        let _ = self.finished.recv_timeout(Duration::from_secs(1));
        std::mem::take(&mut *lock(&self.content))
    }
}

fn lock(content: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    content.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
