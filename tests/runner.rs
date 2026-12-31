//! The process runner: kills, timeouts and leftovers.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Project, fixture};
use crashdummy::runner::{self, Env, Exit, Program, RunSpec, Stdin, Stdout};

fn spec(dir: &Path, name: &str, args: &[&str]) -> RunSpec {
    RunSpec {
        program: Program::Direct { path: fixture(name), args: args.iter().map(Into::into).collect() },
        dir: dir.to_owned(),
        env: Env::default(),
        stdin: Stdin::Null,
        stdout: Stdout::Capture,
        kill_after: None,
        timeout: Duration::from_secs(30),
    }
}

#[test]
fn a_planned_kill_is_prompt_and_told_apart_from_a_timeout() {
    let project = Project::new(&[]);
    let mut spec = spec(&project.dir, "sleeps", &[]);
    spec.kill_after = Some(Duration::from_millis(50));
    let run = runner::run(&spec).unwrap();
    assert_eq!(run.exit, Exit::Killed);
    assert!(run.duration >= Duration::from_millis(50) && run.duration < Duration::from_secs(2), "{run:?}");

    spec.kill_after = None;
    spec.timeout = Duration::from_millis(50);
    assert_eq!(runner::run(&spec).unwrap().exit, Exit::TimedOut);
}

#[test]
fn a_kill_planned_after_the_end_changes_nothing() {
    let project = Project::new(&[]);
    let mut spec = spec(&project.dir, "exits_with", &["3"]);
    spec.kill_after = Some(Duration::from_secs(20));
    let started = Instant::now();
    assert_eq!(runner::run(&spec).unwrap().exit, Exit::Code(3));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn background_children_end_with_the_command() {
    for _ in 0..5 {
        let project = Project::new(&[]);
        let run = runner::run(&spec(&project.dir, "leaves_child", &[])).unwrap();
        assert_eq!(run.exit, Exit::Code(0));
        let tick = project.dir.join("tick.txt");
        let first = std::fs::read(&tick).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(first, std::fs::read(&tick).unwrap(), "the child is still running");
    }
}

#[test]
fn dropping_a_running_command_kills_it() {
    let project = Project::new(&[]);
    let started = Instant::now();
    drop(runner::spawn(&spec(&project.dir, "sleeps", &[])).unwrap());
    assert!(started.elapsed() < Duration::from_secs(5));
}
