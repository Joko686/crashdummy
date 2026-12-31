//! A pseudo-terminal from `openpty`. It does not become the controlling terminal, so a
//! program that asks for a password through `/dev/tty` fails instead of waiting.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{COLUMNS, ROWS};
use crate::error::{Error, Result};
use crate::runner::platform::{self, Tree};
use crate::runner::{Capture, Exit, Program, RunSpec, Stdin};

pub struct Session {
    child: Child,
    tree: Tree,
    output: Capture,
    /// Set once nothing is left that could write.
    ended: Arc<AtomicBool>,
    done: bool,
}

/// Reads our side of the terminal and holds the other side open meanwhile. Without that,
/// macOS throws away output that is still on its way when the command, the last user of
/// the terminal, exits: in measurements that was one short run in a hundred.
struct Screen {
    master: File,
    _slave: OwnedFd,
    ended: Arc<AtomicBool>,
}

impl Read for Screen {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            // Asked before reading: what was written until then is there to be read.
            let ended = self.ended.load(Ordering::Acquire);
            match self.master.read(buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if ended {
                        return Ok(0);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                result => return result,
            }
        }
    }
}

impl Session {
    pub fn start(spec: &RunSpec) -> Result<Self> {
        let Program::Direct { path, args } = &spec.program else {
            return Err(Error::msg("shell lines cannot run in a terminal"));
        };
        let terminal = |e: io::Error| Error::msg(format!("cannot open a terminal: {e}"));
        let (master, slave) = open().map_err(terminal)?;
        let kept = slave.try_clone().map_err(terminal)?;
        let second = slave.try_clone().map_err(terminal)?;

        let mut command = Command::new(path);
        command.args(args).current_dir(&spec.dir);
        if spec.env.clear {
            command.env_clear();
        }
        for name in &spec.env.remove {
            command.env_remove(name);
        }
        command.envs(spec.env.set.iter().map(|(name, value)| (name, value)));
        command.stdin(match &spec.stdin {
            Stdin::File(path) => File::open(path).map_err(|e| Error::io("open", path, &e))?.into(),
            Stdin::Null | Stdin::Closed => Stdio::null(),
        });
        command.stdout(slave).stderr(second);
        platform::prepare(&mut command, false);
        let (child, tree) = platform::start(&mut command)
            .map_err(|e| Error::msg(format!("cannot start {}: {e}", path.display())))?;
        let ended = Arc::new(AtomicBool::new(false));
        let screen = Screen { master: File::from(master), _slave: kept, ended: Arc::clone(&ended) };
        Ok(Session { child, tree, output: Capture::start(Some(screen), None), ended, done: false })
    }

    pub fn has_exited(&mut self) -> Result<bool> {
        self.tree.has_exited(&mut self.child)
    }

    /// Ends whatever is still running and returns how the command ended and what it wrote.
    pub fn finish(mut self) -> Result<(Exit, Vec<u8>)> {
        let status = self.end().map_err(|e| Error::msg(format!("cannot wait for the command: {e}")))?;
        Ok((platform::exit(status), self.output.take()))
    }

    fn end(&mut self) -> io::Result<std::process::ExitStatus> {
        self.tree.kill(&mut self.child);
        let status = self.child.wait()?;
        self.done = true;
        self.tree.wait_until_gone();
        self.ended.store(true, Ordering::Release);
        Ok(status)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.end();
        }
    }
}

/// Our side and the side of the command.
fn open() -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize { ws_row: ROWS, ws_col: COLUMNS, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: the pointers are valid for the call; null means default settings and no name.
    let result = unsafe {
        libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut size)
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `openpty` succeeded, so both descriptors are open and belong to us alone.
    let pair = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    for side in [&pair.0, &pair.1] {
        // SAFETY: a plain system call on an open descriptor. The command must not inherit
        // these; the standard library duplicates its side to descriptors 1 and 2.
        if unsafe { libc::fcntl(side.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    let master = pair.0.as_raw_fd();
    // SAFETY: plain system calls on an open descriptor. Reading must not wait, because the
    // end of the command does not end the terminal.
    let flags = unsafe { libc::fcntl(master, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(pair)
}
