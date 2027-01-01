//! Like in [`runner`](crate::runner), every app leads a process group. Apps are more likely
//! to start processes that leave it. Linux finds those by a variable in their environment,
//! macOS by looking regularly who has started whom.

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
    #[cfg(target_os = "macos")]
    family: std::cell::RefCell<family::Family>,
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
        #[cfg(target_os = "macos")]
        family: Default::default(),
    };
    Ok((process, stdout, stderr))
}

impl Process {
    pub fn exit(&mut self) -> io::Result<Option<Exit>> {
        // Whoever started a process is only known while both are running.
        #[cfg(target_os = "macos")]
        self.scan();
        // Waiting for it would free its id, and with it the id of the group that `kill` needs.
        // That may only happen when nobody is left in the group.
        if self.exit.is_none() && self.tree.has_exited(&mut self.child).map_err(io::Error::other)? {
            self.exit = self.tree.peek_exit();
        }
        Ok(self.exit)
    }

    pub fn running(&self) -> Vec<String> {
        self.scan().into_iter().map(|(_, name)| name).collect()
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
        for (id, _) in self.scan() {
            // SAFETY: a plain system call. The process was just found to belong to this app.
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

    #[cfg(target_os = "macos")]
    fn scan(&self) -> Vec<(libc::pid_t, String)> {
        self.family.borrow_mut().members(self.tree.id())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Everything has been killed by now; this frees the id.
        let _ = self.child.wait();
    }
}

#[cfg(target_os = "macos")]
mod family {
    use std::collections::HashSet;
    use std::ffi::CStr;

    use libc::{c_int, pid_t, proc_bsdinfo};

    /// Every process of the app that was seen so far, with the time of its start, since ids
    /// are used again.
    #[derive(Debug, Default)]
    pub struct Family {
        known: HashSet<(pid_t, u64, u64)>,
    }

    impl Family {
        /// The running processes that are in this group, were started by a known one, or are
        /// known themselves.
        pub fn members(&mut self, group: pid_t) -> Vec<(pid_t, String)> {
            let all = processes();
            let key = |p: &proc_bsdinfo| (p.pbi_pid as pid_t, p.pbi_start_tvsec, p.pbi_start_tvusec);
            self.known.retain(|known| all.iter().any(|process| key(process) == *known));
            loop {
                let before = self.known.len();
                for process in &all {
                    let parent = process.pbi_ppid as pid_t;
                    if process.pbi_pgid as pid_t == group || self.known.iter().any(|(id, ..)| *id == parent) {
                        self.known.insert(key(process));
                    }
                }
                // Until there are no more grandchildren.
                if self.known.len() == before {
                    break;
                }
            }
            let members = all.iter().filter(|process| self.known.contains(&key(process)));
            members.map(|process| (process.pbi_pid as pid_t, name(process))).collect()
        }
    }

    /// Without ended ones that only wait for their parent to notice.
    fn processes() -> Vec<proc_bsdinfo> {
        // SAFETY: without a buffer, this only tells the number.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        // Some more may start in the meantime.
        let mut ids: Vec<pid_t> = vec![0; usize::try_from(count).unwrap_or(0) + 64];
        // SAFETY: the buffer is as long as it says.
        let count =
            unsafe { libc::proc_listallpids(ids.as_mut_ptr().cast(), size_of_val(&ids[..]) as c_int) };
        ids.truncate(usize::try_from(count).unwrap_or(0));
        ids.into_iter()
            .filter_map(|id| {
                let size = size_of::<proc_bsdinfo>() as c_int;
                // SAFETY: a plain C struct for which all zeroes is valid, and its true size.
                // The call fails for processes of others, which are not ours anyway.
                unsafe {
                    let mut info: proc_bsdinfo = std::mem::zeroed();
                    let got = libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
                    (got == size && info.pbi_status != libc::SZOMB).then_some(info)
                }
            })
            .collect()
    }

    fn name(process: &proc_bsdinfo) -> String {
        // SAFETY: the system ends both names with a zero.
        let (long, short) =
            unsafe { (CStr::from_ptr(process.pbi_name.as_ptr()), CStr::from_ptr(process.pbi_comm.as_ptr())) };
        let name = if long.is_empty() { short } else { long };
        name.to_string_lossy().into_owned()
    }
}
