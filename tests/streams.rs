//! `stdout-closed`, `stdin-closed`, `no-tty` and `no-color`, and the terminal they use.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Project, fixture};
use crashdummy::pty;
use crashdummy::runner::{Env, Exit, Program, RunSpec, Stdin, Stdout};
use serde_json::Value;

#[track_caller]
fn assert_check(check: &Value, verdict: &str, summary: &str) {
    assert_eq!(check["verdict"], verdict, "{check:#}");
    assert!(check["summary"].as_str().unwrap().contains(summary), "{check:#}");
    if verdict == "fail" || verdict == "warn" {
        let reproduce = check["findings"][0]["reproduce"].as_str().unwrap();
        let start = format!("crashdummy --only {} ", check["id"].as_str().unwrap());
        assert!(reproduce.starts_with(&start), "{check:#}");
    }
}

fn finding(check: &Value) -> String {
    check["findings"][0].to_string()
}

#[test]
fn a_good_command_fails_nothing() {
    let project = Project::with_input();
    for id in ["stdout-closed", "stdin-closed", "no-tty"] {
        assert_check(&project.check(id, "good_atomic", &[]), "pass", "");
    }
    assert_check(&project.check("no-color", "good_atomic", &[]), "skip", "never uses colour");
}

#[test]
fn an_orderly_end_without_a_reader_passes() {
    let check = Project::new(&[]).check("stdout-closed", "prints_a_lot", &["quiet"]);
    assert_check(&check, "pass", "ends cleanly");
    assert!(!check["summary"].as_str().unwrap().contains("too little"), "{check:#}");
}

#[test]
fn a_panic_without_a_reader_is_a_failure_in_both_situations() {
    let check = Project::new(&[]).check("stdout-closed", "prints_a_lot", &["panic"]);
    assert_check(&check, "fail", "reader");
    assert_eq!(check["findings"].as_array().unwrap().len(), 2, "{check:#}");
    assert!(finding(&check).contains("panicked"), "{check:#}");
}

#[test]
fn writing_forever_without_a_reader_is_a_failure() {
    let check = Project::new(&[]).check("stdout-closed", "prints_a_lot", &["retry"]);
    assert_check(&check, "fail", "reader");
    assert!(finding(&check).contains("in time"), "{check:#}");
}

#[test]
fn success_without_the_files_is_a_failure() {
    let check = Project::new(&[]).check("stdout-closed", "prints_a_lot", &["lie"]);
    assert_check(&check, "fail", "reader");
    assert!(finding(&check).contains("reports success, but out.txt: missing"), "{check:#}");
}

#[test]
fn without_output_there_is_nothing_to_test() {
    let project = Project::new(&[]);
    assert_check(&project.check("stdout-closed", "quick", &[]), "skip", "prints nothing");
    assert_check(&project.check("no-tty", "quick", &[]), "skip", "prints nothing");
}

#[test]
fn a_file_in_place_of_stdin_is_noticed() {
    let check = Project::new(&[]).check("stdin-closed", "loses_descriptor", &[]);
    if cfg!(unix) {
        assert_check(&check, "fail", "closed standard input");
        assert!(finding(&check).contains("out.txt: empty"), "{check:#}");
    } else {
        assert_check(&check, "pass", "same result");
    }
}

#[test]
fn reading_a_closed_stdin_passes() {
    assert_check(&Project::new(&[]).check("stdin-closed", "reads_stdin", &[]), "pass", "same result");
}

#[test]
fn with_an_input_file_only_crashes_and_hangs_count() {
    let project = Project::new(&[("lines.txt", "one\nend\n")]);
    let run = |args: &[&str]| {
        let options = ["--only", "stdin-closed", "--stdin", "lines.txt"];
        let (report, _) = project.report(&options, &fixture("reads_stdin"), args);
        assert_eq!(report["baseline"]["problem"], Value::Null, "{report:#}");
        report["checks"][0].clone()
    };
    assert_check(&run(&[]), "pass", "not judged");
    let check = run(&["until-end"]);
    assert_check(&check, "fail", "closed standard input");
    assert!(finding(&check).contains("in time"), "{check:#}");
}

#[test]
fn colour_in_a_pipe_is_a_warning_and_ignores_no_color() {
    let project = Project::new(&[]);
    let check = project.check("no-tty", "colours", &["always"]);
    assert_check(&check, "warn", "escape codes");
    assert!(finding(&check).contains(r"stdout: \\e[31mred\\e[0m"), "{check:#}");
    let check = project.check("no-color", "colours", &["always"]);
    assert_check(&check, "fail", "NO_COLOR");
    assert!(finding(&check).contains("in a pipe"), "{check:#}");
}

#[test]
fn colour_on_a_terminal_follows_no_color_or_not() {
    let project = Project::new(&[]);
    for mode in ["polite", "stubborn", "never"] {
        assert_check(&project.check("no-tty", "colours", &[mode]), "pass", "no escape codes");
    }
    assert_check(&project.check("no-color", "colours", &["polite"]), "pass", "on a terminal");
    assert_check(&project.check("no-color", "colours", &["never"]), "skip", "never uses colour");
    let check = project.check("no-color", "colours", &["stubborn"]);
    assert_check(&check, "fail", "NO_COLOR");
    assert!(finding(&check).contains("on a terminal"), "{check:#}");
}

#[test]
fn an_explicit_colour_option_is_the_users_choice() {
    let project = Project::new(&[]);
    for id in ["no-tty", "no-color"] {
        assert_check(&project.check(id, "colours", &["always", "--color=always"]), "skip", "command line");
    }
}

fn terminal(dir: &Path, name: &str, args: &[&str], timeout: Duration) -> RunSpec {
    RunSpec {
        program: Program::Direct { path: fixture(name), args: args.iter().map(Into::into).collect() },
        dir: dir.to_owned(),
        env: Env::default(),
        stdin: Stdin::Null,
        stdout: Stdout::Capture,
        kill_after: None,
        timeout,
    }
}

#[test]
fn a_terminal_run_shows_everything_and_reports_the_exit_code() {
    let project = Project::new(&[]);
    // macOS once lost the output of one run in a hundred.
    for _ in 0..150 {
        let run = pty::run(&terminal(&project.dir, "colours", &["always"], Duration::from_secs(30))).unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(text.contains("[31m") && text.contains("stdin:false stdout:true"), "{text:?}");
        assert_eq!(run.exit, Exit::Code(0));
    }
    let run = pty::run(&terminal(&project.dir, "exits_with", &["7"], Duration::from_secs(30))).unwrap();
    assert_eq!(run.exit, Exit::Code(7));
    // Windows describes the screen in pieces, so longer text may be interrupted.
    assert!(String::from_utf8_lossy(&run.stdout).contains("exiting"), "{run:?}");
}

#[test]
fn a_terminal_run_ends_with_its_timeout_and_its_children() {
    let project = Project::new(&[]);
    let started = Instant::now();
    let run = pty::run(&terminal(&project.dir, "sleeps", &[], Duration::from_millis(100))).unwrap();
    assert_eq!(run.exit, Exit::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(10));

    pty::run(&terminal(&project.dir, "leaves_child", &[], Duration::from_secs(30))).unwrap();
    let tick = project.dir.join("tick.txt");
    let first = std::fs::read(&tick).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(first, std::fs::read(&tick).unwrap(), "the child is still running");
}
