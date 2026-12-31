mod common;

use common::Project;

#[test]
fn a_repeatable_command_passes() {
    let check = Project::with_input().check("run-twice", "good_atomic", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
}

#[test]
fn growing_output_is_a_warning() {
    let check = Project::new(&[]).check("run-twice", "appends", &[]);
    assert_eq!(check["verdict"], "warn", "{check:#}");
    assert!(check["findings"][0]["summary"].as_str().unwrap().contains("log.txt"), "{check:#}");
}

#[test]
fn a_failing_second_run_is_a_failure_with_a_reproduce_command() {
    let check = Project::new(&[]).check("run-twice", "refuses_second_run", &[]);
    assert_eq!(check["verdict"], "fail", "{check:#}");
    let finding = &check["findings"][0];
    assert!(
        finding["reproduce"].as_str().unwrap().starts_with("crashdummy --only run-twice -- "),
        "{check:#}"
    );
    assert!(finding["details"].to_string().contains("cannot create out"), "{check:#}");
}
