//! What happens before any check: honest reporting of commands that cannot be rated,
//! and keeping the original directory untouched.

mod common;

use common::{Project, fixture};
use serde_json::Value;

#[test]
fn the_original_directory_is_never_changed() {
    let project = Project::with_input();
    let (report, code) = project.report(&[], &fixture("good_atomic"), &[]);
    assert_eq!(report["baseline"]["problem"], Value::Null, "{report:#}");
    assert_eq!(report["baseline"]["writes"], 1);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(project.files(), ["in.txt"]);
}

#[test]
fn a_failing_command_is_not_rated() {
    let (report, code) = Project::new(&[]).report(&[], &fixture("exits_with"), &["7"]);
    assert_eq!(code, 3);
    assert_eq!(report["rating"], Value::Null);
    assert_eq!(report["checks"], Value::Array(vec![]));
    let problem = report["baseline"]["problem"].as_str().unwrap();
    assert!(problem.contains("exited with code 7"), "{problem}");
    assert!(report["notes"].to_string().contains("exiting with 7"), "{report:#}");
}

#[test]
fn an_expected_exit_code_is_fine() {
    let (report, code) = Project::new(&[]).report(&["--expect-exit", "7"], &fixture("exits_with"), &["7"]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(report["baseline"]["exit_code"], 7);
}

#[test]
fn a_crash_that_is_expected_is_not_held_against_the_command() {
    let options = ["--expect-exit", "101", "--only", "run-twice,double-start,path-spaces,kill-recover"];
    let (report, code) = Project::new(&[]).report(&options, &fixture("exits_with"), &["panic"]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(report["rating"]["stars"], 5.0, "{report:#}");
}

#[test]
fn a_command_that_depends_on_the_clock_is_not_rated() {
    let (report, code) = Project::new(&[]).report(&[], &fixture("writes_clock"), &[]);
    assert_eq!(code, 3, "{report:#}");
    let problem = report["baseline"]["problem"].as_str().unwrap();
    assert!(problem.contains("not deterministic") && problem.contains("stamp.txt"), "{problem}");
}

#[test]
fn ignore_and_verify_make_a_changing_file_acceptable() {
    let program = fixture("writes_clock");
    let (report, code) = Project::new(&[]).report(&["--ignore", "stamp.txt"], &program, &[]);
    assert_eq!(code, 0, "{report:#}");

    let exists = if cfg!(windows) { "if not exist stamp.txt exit 1" } else { "test -f stamp.txt" };
    let (report, code) = Project::new(&[]).report(&["--verify", exists], &program, &[]);
    assert_eq!(code, 0, "{report:#}");

    let (report, code) = Project::new(&[]).report(&["--verify", "exit 4"], &program, &[]);
    assert_eq!(code, 3, "{report:#}");
    assert!(report["baseline"]["problem"].as_str().unwrap().contains("verify"), "{report:#}");
}

#[test]
fn a_hanging_command_is_stopped() {
    let started = std::time::Instant::now();
    let (report, code) = Project::new(&[]).report(&["--timeout", "1"], &fixture("sleeps"), &[]);
    assert_eq!(code, 3);
    assert!(report["baseline"]["problem"].as_str().unwrap().contains("in time"), "{report:#}");
    assert!(started.elapsed().as_secs() < 20);
}

#[test]
fn the_sandbox_path_in_a_file_is_not_a_difference() {
    let (report, code) = Project::new(&[]).report(&[], &fixture("writes_cwd"), &[]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(report["baseline"]["stdout_stable"], true);
}

#[test]
fn a_relative_program_runs_from_the_copy() {
    let project = Project::new(&[]);
    let name = format!("tool{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(fixture("writes_cwd"), project.dir.join(&name)).unwrap();
    let relative = std::path::Path::new(".").join(&name);
    let (report, code) = project.report(&[], &relative, &[]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(project.files(), [name]);
}

#[test]
fn arguments_into_the_original_directory_are_refused() {
    let project = Project::with_input();
    let original = std::fs::canonicalize(&project.dir).unwrap().join("in.txt");
    let original = original.to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
    let output = project.crashdummy(&[], &fixture("exits_with"), &["0", &original]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--allow-outside"));
    let output = project.crashdummy(&["--allow-outside"], &fixture("exits_with"), &["0", &original]);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn wrong_usage_is_answered_without_a_panic() {
    let project = Project::new(&[("big.bin", &"x".repeat(1_500_000))]);
    let program = fixture("exits_with");
    for (options, program, expected) in [
        (&["--only", "nonsense"][..], program.as_path(), "unknown check"),
        (&[][..], std::path::Path::new("no-such-program-here"), "command not found"),
        (&["--dir", "no-such-dir"][..], program.as_path(), "no-such-dir"),
        (&["--max-copy-mb", "1"][..], program.as_path(), "too large"),
    ] {
        let output = project.crashdummy(options, program, &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{options:?}: {stderr}");
        assert!(stderr.contains(expected), "{options:?}: {stderr}");
    }
    let output = project.crashdummy(&["--max-copy-mb", "1", "--exclude", "*.bin"], &program, &[]);
    assert_eq!(output.status.code(), Some(0));
}
