//! `stdout-closed` and `stdin-closed`.

mod common;

use common::{Project, fixture};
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
    for id in ["stdout-closed", "stdin-closed"] {
        assert_check(&project.check(id, "good_atomic", &[]), "pass", "");
    }
}

#[test]
fn an_orderly_end_without_a_reader_passes() {
    let check = Project::new(&[]).check("stdout-closed", "prints_a_lot", &["quiet"]);
    assert_check(&check, "pass", "orderly");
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
    let check = Project::new(&[]).check("stdout-closed", "quick", &[]);
    assert_check(&check, "skip", "prints nothing");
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
