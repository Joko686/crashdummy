//! `double-start` against programs that do and do not cope with a second instance.

mod common;

use common::Project;

const ID: &str = "double-start";

#[test]
fn independent_instances_pass() {
    let check = Project::with_input().check(ID, "good_atomic", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
    assert!(check["summary"].as_str().unwrap().contains("both instances succeeded"), "{check:#}");
}

#[test]
fn a_polite_refusal_passes() {
    for name in ["polite_lock", "stale_lock"] {
        let check = Project::new(&[]).check(ID, name, &[]);
        assert_eq!(check["verdict"], "pass", "{check:#}");
        assert!(check["summary"].as_str().unwrap().contains("refused"), "{check:#}");
    }
}

#[test]
fn waiting_for_the_other_instance_passes() {
    let check = Project::new(&[]).check(ID, "stale_lock", &["wait"]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn a_silent_refusal_is_a_warning() {
    let check = Project::new(&[]).check(ID, "stale_lock", &["silent"]);
    assert_eq!(check["verdict"], "warn", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("without any message"), "{check:#}");
}

#[test]
fn a_crash_of_the_second_instance_is_a_failure() {
    let check = Project::new(&[]).check(ID, "stale_lock", &["panic"]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("unhandled error"), "{check:#}");
}

#[test]
fn a_racy_lock_corrupts_the_file() {
    let check = Project::new(&[]).check(ID, "lock_race", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    let finding = &check["findings"][0];
    assert!(finding["summary"].as_str().unwrap().contains("out.txt: different content"), "{check:#}");
    assert!(finding["reproduce"].as_str().unwrap().starts_with("crashdummy --only double-start -- "));
}

#[test]
fn two_instances_that_both_give_up_are_a_failure() {
    let check = Project::new(&[]).check(ID, "refuse_each_other", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("both failed"), "{check:#}");
}

#[test]
fn growing_output_may_count_once_or_twice() {
    let check = Project::new(&[]).check(ID, "appends", &[]);
    assert!(check["verdict"] == "pass" || check["verdict"] == "skip", "{check:#}");
}
