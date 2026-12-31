//! `kill-torn` and `kill-recover` against programs with and without the defect.

mod common;

use common::{Project, fixture};
use serde_json::Value;

/// The words after `--kill-at` in the reproduce command of the first finding.
fn kill_at(check: &Value) -> &str {
    let reproduce = check["findings"][0]["reproduce"].as_str().unwrap();
    reproduce.split_once(" --kill-at ").unwrap().1.split(' ').next().unwrap()
}

fn check_with(project: &Project, options: &[&str], name: &str) -> Value {
    let (report, _) = project.report(options, &fixture(name), &[]);
    assert_eq!(report["baseline"]["problem"], Value::Null, "{report:#}");
    report["checks"][0].clone()
}

fn old_data() -> Project {
    Project::new(&[("data.bin", &"old block\n".repeat(10))])
}

#[test]
fn an_atomic_writer_passes_both() {
    for id in ["kill-torn", "kill-recover"] {
        let check = Project::with_input().check(id, "good_atomic", &[]);
        assert_eq!(check["verdict"], "pass", "{check:#}");
        assert!(check["summary"].as_str().unwrap().starts_with("killed "), "{check:#}");
    }
}

#[test]
fn an_operating_system_lock_passes_both() {
    for id in ["kill-torn", "kill-recover"] {
        let check = Project::new(&[]).check(id, "polite_lock", &[]);
        assert_eq!(check["verdict"], "pass", "{check:#}");
    }
}

#[test]
fn writing_in_place_is_torn_but_recovers() {
    let project = Project::new(&[]);
    let check = project.check("kill-torn", "writes_in_place", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    assert_eq!(check["severity"], "critical");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("out.txt is "), "{check:#}");
    let check = project.check("kill-recover", "writes_in_place", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn the_reproduce_command_of_a_torn_file_works() {
    let project = Project::new(&[]);
    let check = project.check("kill-torn", "writes_in_place", &[]);
    let again =
        check_with(&project, &["--only", "kill-torn", "--kill-at", kill_at(&check)], "writes_in_place");
    assert_eq!(again["verdict"], "fail", "first: {check:#}\nagain: {again:#}");
}

#[test]
fn a_short_write_after_a_long_computation_is_caught() {
    // The only evenly spaced kill comes long before the write.
    let options = ["--only", "kill-torn", "--kills", "1"];
    let check = check_with(&Project::new(&[]), &options, "writes_late");
    assert_eq!(check["verdict"], "fail", "{check:#}");
    assert!(check["findings"][0]["details"].to_string().contains("right after a file changed"), "{check:#}");
}

#[test]
fn a_destroyed_input_fails_both() {
    for id in ["kill-torn", "kill-recover"] {
        let check = Project::with_input().check(id, "rewrites_input", &[]);
        assert_eq!(check["verdict"], "fail", "{check:#}");
        assert!(check["findings"][0]["summary"].as_str().unwrap().contains("in.txt"), "{check:#}");
    }
}

#[test]
fn a_file_between_old_and_new_is_a_warning() {
    let check = old_data().check("kill-torn", "overwrites_blocks", &[]);
    assert_eq!(check["verdict"], "warn", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("data.bin is neither"), "{check:#}");
    let check = old_data().check("kill-recover", "overwrites_blocks", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn a_stale_lock_blocks_the_next_run() {
    let project = Project::new(&[]);
    let check = project.check("kill-recover", "stale_lock", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    let finding = &check["findings"][0];
    assert!(finding["summary"].as_str().unwrap().contains("exited with code 1"), "{check:#}");
    assert!(finding["details"].to_string().contains("app.lock: left over"), "{check:#}");
    assert!(finding["details"].to_string().contains("another instance is running"), "{check:#}");
    let again = check_with(&project, &["--only", "kill-recover", "--kill-at", kill_at(&check)], "stale_lock");
    assert_eq!(again["verdict"], "fail", "{again:#}");
    // The lock is not part of the result, so it does not count as a torn file.
    let check = project.check("kill-torn", "stale_lock", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn a_next_run_that_waits_forever_is_a_failure() {
    let check = Project::new(&[]).check("kill-recover", "stale_lock", &["wait"]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("in time"), "{check:#}");
}

#[test]
fn a_leftover_temporary_file_is_a_warning() {
    let project = Project::new(&[]);
    let check = project.check("kill-recover", "stray_temp", &[]);
    assert_eq!(check["verdict"], "warn", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains(".tmp: left over"), "{check:#}");
    let check = project.check("kill-torn", "stray_temp", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
    let check = check_with(&project, &["--only", "kill-recover", "--ignore", "*.tmp"], "stray_temp");
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn a_wrong_continuation_is_a_failure() {
    let check = Project::new(&[]).check("kill-recover", "resumes_wrongly", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    let summary = check["findings"][0]["summary"].as_str().unwrap();
    assert!(summary.contains("then run again: out.txt: different content"), "{check:#}");
}

#[test]
fn a_run_that_ends_before_the_kill_is_never_a_pass() {
    for id in ["kill-torn", "kill-recover"] {
        // Without any file activity there is nothing to react to either.
        let options = ["--only", id, "--kill-at", "60000"];
        let check = check_with(&Project::new(&[]), &options, "exits_with");
        assert_eq!(check["verdict"], "skip", "{check:#}");
        assert!(check["summary"].as_str().unwrap().contains(" ms"), "{check:#}");
        let check = Project::new(&[]).check(id, "quick", &[]);
        assert!(check["verdict"] == "pass" || check["verdict"] == "skip", "{check:#}");
    }
}

#[test]
fn a_command_without_output_files_says_so() {
    for id in ["kill-torn", "kill-recover"] {
        let check = Project::new(&[]).check(id, "sleeps", &["60"]);
        assert_eq!(check["verdict"], "pass", "{check:#}");
        assert!(check["summary"].as_str().unwrap().contains("changes no files"), "{check:#}");
    }
}

#[test]
fn files_that_differ_between_normal_runs_are_not_judged() {
    let options = ["--only", "kill-torn", "--verify", "exit 0"];
    let check = check_with(&Project::new(&[]), &options, "writes_clock");
    assert_eq!(check["verdict"], "skip", "{check:#}");
}
