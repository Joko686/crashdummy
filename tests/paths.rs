mod common;

use common::{Project, fixture};
use serde_json::Value;

const ALL: [&str; 4] = ["path-spaces", "path-unicode", "path-long", "read-only"];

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
fn a_careful_command_passes_everything() {
    for id in ALL {
        assert_verdict(&Project::with_input().check(id, "good_atomic", &[]), "pass");
    }
}

#[test]
fn writing_the_own_path_is_no_false_alarm() {
    for id in ALL {
        let project = Project::new(&[("sub/in.txt", "x")]);
        assert_verdict(&project.check(id, "writes_cwd", &[]), "pass");
    }
}

#[test]
fn splitting_at_spaces_is_found() {
    assert_verdict(&Project::new(&[]).check("path-spaces", "splits_path", &[]), "fail");
}

#[test]
fn mangling_non_ascii_names_is_found() {
    assert_verdict(&Project::new(&[]).check("path-unicode", "mangles_unicode", &[]), "fail");
}

#[test]
fn a_short_path_buffer_is_found() {
    assert_verdict(&Project::new(&[]).check("path-long", "short_buffer", &[]), "fail");
}

#[test]
fn a_long_path_is_skipped_when_there_is_no_room() {
    let name = "n".repeat(if cfg!(windows) { 90 } else { 250 });
    let deep = if cfg!(windows) { name } else { [name.as_str(); 2].join("/") };
    // Linux has room for far longer paths than this.
    if cfg!(target_os = "linux") {
        return;
    }
    let check = Project::new(&[(deep.as_str(), "x")]).check("path-long", "writes_cwd", &[]);
    assert_verdict(&check, "skip");
}

#[test]
fn an_ignored_write_error_is_found() {
    let check = Project::new(&[]).check("read-only", "ignores_write_error", &[]);
    assert_verdict(&check, "fail");
    assert!(check["summary"].as_str().unwrap().contains("success"), "{check:#}");
}

#[test]
fn failing_without_a_message_is_found() {
    let check = Project::new(&[]).check("read-only", "ignores_write_error", &["silent"]);
    assert_verdict(&check, "fail");
    assert!(check["summary"].as_str().unwrap().contains("without any message"), "{check:#}");
}

#[test]
fn a_command_that_writes_nothing_still_works_read_only() {
    assert_verdict(&Project::with_input().check("read-only", "exits_with", &["0"]), "pass");
}

#[test]
fn writing_only_ignored_files_is_no_reason_to_fail() {
    let (report, _) = Project::new(&[]).report(
        &["--only", "read-only", "--ignore", "stamp.txt"],
        &fixture("writes_clock"),
        &[],
    );
    assert_eq!(report["checks"][0]["verdict"], "pass", "{report:#}");
}

#[test]
fn the_permissions_are_restored() {
    let project = Project::with_input();
    let (report, _) = project.report(&["--keep", "--only", "read-only"], &fixture("good_atomic"), &[]);
    assert_eq!(report["checks"][0]["verdict"], "pass", "{report:#}");
    let note = report["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|note| note.as_str().unwrap().strip_prefix("kept all sandboxes in "))
        .unwrap();
    let kept = std::path::PathBuf::from(note);
    for entry in std::fs::read_dir(&kept).unwrap() {
        let path = entry.unwrap().path();
        // The sandbox directories and the seed; every working directory must accept files.
        let work = path.join("w");
        if work.is_dir() {
            for dir in std::fs::read_dir(work).unwrap() {
                std::fs::write(dir.unwrap().path().join("probe"), "x").unwrap();
            }
        }
    }
    std::fs::remove_dir_all(kept).unwrap();
}

#[test]
fn success_with_another_exit_code_is_still_a_claim_of_success() {
    let program = fixture("ignores_write_error");
    let (report, _) =
        Project::new(&[]).report(&["--only", "read-only", "--expect-exit", "3"], &program, &["3"]);
    assert_eq!(report["checks"][0]["verdict"], "fail", "{report:#}");
}
