//! Like in [`runner`](crate::runner), every app leads a process group. Apps are more likely
//! to start processes that leave it, so on Linux those are found by a variable in their
//! environment.

use std::io;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};

use super::{Asked, Launch, Window};
use crate::app::guard::Guard;
use crate::runner::Exit;
use crate::runner::platform::{self, Tree};

#[cfg(target_os = "linux")]
const MARK: &str = "CRASHDUMMY_APP";

#[derive(Debug)]
pub struct Process {
    child: Child,
    tree: Tree,
    exit: Option<Exit>,
    #[cfg(target_os = "linux")]
    mark: String,
}

pub fn start(launch: &Launch, guard: &Guard) -> io::Result<(Process, ChildStdout, ChildStderr)> {
    let mut command = Command::new(&launch.path);
    command.args(&launch.args).current_dir(&launch.dir);
    for name in &launch.env.remove {
        command.env_remove(name);
    }
    command.envs(launch.env.set.iter().map(|(name, value)| (name, value)));
    #[cfg(target_os = "linux")]
    let mark = {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mark = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        command.env(MARK, &mark);
        mark
    };
    let mut command = guard.inner.protect(command);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    platform::prepare(&mut command, false);
    let (mut child, tree) = platform::start(&mut command)?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(io::Error::other("no output"));
    };
    let process = Process {
        child,
        tree,
        exit: None,
        #[cfg(target_os = "linux")]
        mark,
    };
    Ok((process, stdout, stderr))
}

impl Process {
    pub fn exit(&mut self) -> io::Result<Option<Exit>> {
        // Waiting for it would free its id, and with it the id of the group that `kill` needs.
        // That may only happen when nobody is left in the group.
        if self.exit.is_none() && self.tree.has_exited(&mut self.child).map_err(io::Error::other)? {
            self.exit = self.tree.peek_exit();
        }
        Ok(self.exit)
    }

    pub fn running(&self) -> Vec<String> {
        #[cfg(target_os = "linux")]
        return self.scan().into_iter().map(|(_, name)| name).collect();
        #[cfg(not(target_os = "linux"))]
        return group_members(self.tree.id());
    }

    pub fn windows(&self) -> Vec<Window> {
        Vec::new()
    }

    pub fn ask_to_stop(&self) -> io::Result<Asked> {
        // SAFETY: a plain system call. The id of the group stays taken until `self` is dropped.
        if unsafe { libc::kill(-self.tree.id(), libc::SIGTERM) } == 0 {
            return Ok(Asked::Terminate);
        }
        let error = io::Error::last_os_error();
        // Everybody in the group has already ended.
        let gone = matches!(error.raw_os_error(), Some(libc::ESRCH | libc::EPERM));
        if gone { Ok(Asked::Terminate) } else { Err(error) }
    }

    pub fn kill(&mut self) {
        self.tree.kill(&mut self.child);
        #[cfg(target_os = "linux")]
        for (id, _) in self.scan() {
            // SAFETY: a plain system call. The process carries the mark of this app.
            unsafe { libc::kill(id, libc::SIGKILL) };
        }
    }

    /// All processes that belong to the group or carry the mark. Ended ones, which only
    /// wait for their parent to notice, do not count.
    #[cfg(target_os = "linux")]
    fn scan(&self) -> Vec<(libc::pid_t, String)> {
        let mark = format!("{MARK}={}", self.mark).into_bytes();
        let mut found = Vec::new();
        for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(id) = entry.file_name().to_str().and_then(|name| name.parse().ok()) else { continue };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
            // `12 (name) S 1 12 ...`, where the name may contain anything.
            let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
            let mut fields = stat[close + 1..].split_whitespace();
            let (state, group) = (fields.next(), fields.nth(1).and_then(|g| g.parse::<libc::pid_t>().ok()));
            if matches!(state, None | Some("Z" | "X")) {
                continue;
            }
            let marked = || {
                std::fs::read(entry.path().join("environ"))
                    .is_ok_and(|all| all.split(|&b| b == 0).any(|variable| variable == mark))
            };
            if group == Some(self.tree.id()) || marked() {
                found.push((id, stat[open + 1..close].to_owned()));
            }
        }
        found
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Everything has been killed by now; this frees the id.
        let _ = self.child.wait();
    }
}

#[cfg(not(target_os = "linux"))]
fn group_members(group: libc::pid_t) -> Vec<String> {
    let output = Command::new("/bin/ps").args(["-A", "-o", "pgid=,stat=,comm="]).output();
    let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (id, rest) = line.trim_start().split_once(' ')?;
            let (state, name) = rest.trim_start().split_once(' ')?;
            let name = name.trim().rsplit('/').next()?;
            (id.parse() == Ok(group) && !state.starts_with('Z')).then(|| name.to_owned())
        })
        .collect()
}
