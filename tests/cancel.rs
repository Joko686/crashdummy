//! What is left behind when a test is stopped from outside.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{Project, fixture};

/// A test of a command that takes a minute, with its own directory for temporary files.
struct Stopped {
    project: Project,
    temp: PathBuf,
}

impl Stopped {
    fn new() -> Self {
        let project = Project::new(&[("temp/keep", ""), ("work/x", "")]);
        let temp = project.dir.join("temp");
        Stopped { project, temp }
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        for name in ["TMPDIR", "TEMP", "TMP"] {
            command.env(name, &self.temp);
        }
        command.current_dir(self.project.dir.join("work")).stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    /// Workspaces of crashdummy that exist right now.
    fn workspaces(&self) -> usize {
        std::fs::read_dir(&self.temp)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("crashdummy-"))
            .count()
    }

    fn start(&self, command: &mut Command) -> Child {
        let child = command.spawn().unwrap();
        self.wait_for(|| self.workspaces() == 1, "the test did not start");
        // Long enough for the first run to begin.
        std::thread::sleep(Duration::from_millis(300));
        child
    }

    fn wait_for(&self, condition: impl Fn() -> bool, problem: &str) {
        let started = Instant::now();
        while !condition() {
            assert!(started.elapsed() < Duration::from_secs(15), "{problem}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

const CRASHDUMMY: &str = env!("CARGO_BIN_EXE_crashdummy");

#[test]
fn a_test_ends_with_the_program_that_started_it() {
    let stopped = Stopped::new();
    let mut command = stopped.command(&fixture("starts_command"));
    command.args([CRASHDUMMY, "--progress", "json", "--"]).arg(fixture("sleeps"));
    let mut parent = stopped.start(&mut command);
    parent.kill().unwrap();
    parent.wait().unwrap();
    stopped.wait_for(|| stopped.workspaces() == 0, "the workspace was not removed");
}

#[test]
fn the_next_test_cleans_up_after_a_forced_end() {
    let stopped = Stopped::new();
    let mut killed = stopped.start(stopped.command(Path::new(CRASHDUMMY)).arg("--").arg(fixture("sleeps")));
    // A test that is still running has to keep its workspace.
    let status = || {
        let mut next = stopped.command(Path::new(CRASHDUMMY));
        next.args(["--only", "run-twice", "--"]).arg(fixture("exits_with")).arg("0").status().unwrap()
    };
    assert!(status().success());
    assert_eq!(stopped.workspaces(), 1);
    killed.kill().unwrap();
    killed.wait().unwrap();
    assert!(status().success());
    assert_eq!(stopped.workspaces(), 0);
}

#[test]
#[cfg(unix)]
fn ctrl_c_ends_the_test_and_cleans_up() {
    let stopped = Stopped::new();
    let mut child = stopped.start(stopped.command(Path::new(CRASHDUMMY)).arg("--").arg(fixture("sleeps")));
    // SAFETY: the process is our child and has not been waited for.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert_eq!(stopped.workspaces(), 0);
}
