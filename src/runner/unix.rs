//! Every command becomes the leader of its own session, and with it of its own process
//! group. Killing means signalling that group, so nothing else can be hit. A child that
//! calls `setsid` itself leaves the group and is out of reach.

use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use super::Exit;
use crate::error::{Error, Result};

#[derive(Debug)]
pub struct Tree {
    group: libc::pid_t,
}

pub fn shell(line: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(line);
    command
}

pub fn prepare(command: &mut Command, close_stdin: bool) {
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // A new session also drops the controlling terminal, so a password prompt
            // fails instead of waiting for the user's keyboard.
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            // Nobody could stop the command any more if crashdummy itself is killed.
            #[cfg(target_os = "linux")]
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            if close_stdin {
                libc::close(0);
            }
            Ok(())
        });
    }
}

pub fn start(command: &mut Command) -> io::Result<(Child, Tree)> {
    let child = command.spawn()?;
    let group = child.id() as libc::pid_t;
    Ok((child, Tree { group }))
}

pub fn exit(status: ExitStatus) -> Exit {
    match (status.code(), status.signal()) {
        (Some(code), _) => Exit::Code(code),
        (None, signal) => Exit::Signal(signal.unwrap_or(0)),
    }
}

impl Tree {
    /// Checks without reaping: while the leader is a zombie its id cannot be reused, so
    /// the group can still be signalled safely.
    pub fn has_exited(&mut self, _child: &mut Child) -> Result<bool> {
        // SAFETY: `info` is a plain C struct for which all zeroes is valid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: `info` outlives the call.
        let result = unsafe { libc::waitid(libc::P_PID, self.group as libc::id_t, &mut info, flags) };
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(false);
            }
            return Err(Error::msg(format!("cannot wait for the command: {error}")));
        }
        Ok(info.si_signo == libc::SIGCHLD)
    }

    /// How the leader ended, if it did. Does not reap either.
    pub fn peek_exit(&self) -> Option<Exit> {
        // SAFETY: `info` is a plain C struct for which all zeroes is valid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: `info` outlives the call, and the kernel has filled in the status if there
        // is a signal number.
        unsafe {
            if libc::waitid(libc::P_PID, self.group as libc::id_t, &mut info, flags) != 0
                || info.si_signo != libc::SIGCHLD
            {
                return None;
            }
            let status = info.si_status();
            Some(if info.si_code == libc::CLD_EXITED { Exit::Code(status) } else { Exit::Signal(status) })
        }
    }

    /// The process group, which has the id of its leader.
    pub fn id(&self) -> libc::pid_t {
        self.group
    }

    /// Must be called before the leader is reaped.
    pub fn kill(&mut self, _child: &mut Child) {
        // SAFETY: a plain system call; the group id belongs to our unreaped child.
        unsafe {
            libc::kill(-self.group, libc::SIGKILL);
        }
    }

    /// Killed grandchildren disappear a moment later than the leader.
    pub fn wait_until_gone(&mut self) {
        let deadline = Instant::now() + Duration::from_millis(500);
        // SAFETY: signal 0 only checks whether the group exists.
        while unsafe { libc::kill(-self.group, 0) } == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
