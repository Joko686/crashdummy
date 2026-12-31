mod common;

use std::process::Command;

use common::{Project, fixture};
use serde_json::Value;

const ALL: [&str; 4] = ["locale", "timezone", "no-home", "min-env"];

#[track_caller]
fn assert_verdict(check: &Value, verdict: &str) {
    assert_eq!(check["verdict"], verdict, "{check:#}");
    if verdict == "fail" || verdict == "warn" {
        let reproduce = check["findings"][0]["reproduce"].as_str().unwrap();
        let start = format!("crashdummy --only {} -- ", check["id"].as_str().unwrap());
        assert!(reproduce.starts_with(&start), "{check:#}");
    }
}

#[test]
fn an_independent_command_passes_everything() {
    for id in ALL {
        assert_verdict(&Project::with_input().check(id, "good_atomic", &[]), "pass");
    }
}

#[test]
fn a_decimal_comma_is_a_warning_that_names_the_variables() {
    let check = Project::new(&[]).check("locale", "decimal_comma", &[]);
    // Where German is not installed, Unix has nothing that writes a comma.
    if cfg!(unix) && !check.to_string().contains("de_DE") {
        return;
    }
    assert_verdict(&check, "warn");
    let details = check["findings"][0]["details"].to_string();
    assert!(details.contains("set: LC_ALL="), "{check:#}");
    assert_eq!(check["summary"].as_str().unwrap().contains("variables only"), cfg!(windows), "{check:#}");
}

#[test]
fn crashing_in_another_time_zone_is_a_failure() {
    let check = Project::new(&[]).check("timezone", "reads_timezone", &[]);
    assert_verdict(&check, "fail");
    assert!(check["findings"][0]["details"].to_string().contains("set: TZ="), "{check:#}");
}

#[test]
fn a_missing_home_directory_crash_is_found() {
    let check = Project::new(&[]).check("no-home", "needs_home", &[]);
    assert_verdict(&check, "fail");
    let details = check["findings"][0]["details"].to_string();
    assert!(details.contains("removed: ") && details.contains("HOME"), "{check:#}");
}

#[test]
fn refusing_with_a_message_is_a_warning() {
    let project = Project::new(&[]);
    let output = Command::new(env!("CARGO_BIN_EXE_crashdummy"))
        .args(["--json", "--only", "min-env", "--"])
        .arg(fixture("needs_variable"))
        .env("FIXTURE_SETTING", "1")
        .current_dir(&project.dir)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let check = &report["checks"][0];
    assert_verdict(check, "warn");
    let details = check["findings"][0]["details"].to_string();
    assert!(details.contains("removed every variable except: ") && details.contains("PATH"), "{check:#}");
    assert!(details.contains("FIXTURE_SETTING is not set"), "{check:#}");
}
