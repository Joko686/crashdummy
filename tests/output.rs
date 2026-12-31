//! Report files, colour and the behaviour of the streams of crashdummy itself.

mod common;

use common::{Project, fixture};

/// One quick check is enough here.
const QUICK: [&str; 2] = ["--only", "run-twice"];

#[test]
fn writes_all_report_files_next_to_a_clean_json() {
    let project = Project::with_input();
    let files = ["--html", "report.html", "--svg", "report.svg", "--badge", "badge.svg"];
    let (report, code) = project.report(&[&QUICK[..], &files[..]].concat(), &fixture("good_atomic"), &[]);
    assert_eq!(code, 0, "{report:#}");
    let names = project.files();
    assert_eq!(names, ["badge.svg", "in.txt", "report.html", "report.svg"], "no temporary files are left");
    for (name, start) in [("report.html", "<!doctype html>"), ("report.svg", "<svg"), ("badge.svg", "<svg")] {
        let content = std::fs::read_to_string(project.dir.join(name)).unwrap();
        assert!(content.starts_with(start), "{name}");
        assert!(content.contains("5.0 of 5 stars"), "{name}");
    }
}

#[test]
fn a_file_that_cannot_be_written_is_noticed_before_the_first_run() {
    let project = Project::with_input();
    let started = std::time::Instant::now();
    for target in ["no/such/dir/report.html", "."] {
        let output = project.crashdummy(&["--html", target], &fixture("good_atomic"), &[]);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("cannot write"), "{output:?}");
    }
    assert!(started.elapsed().as_secs() < 5);
    assert_eq!(project.files(), ["in.txt"]);
}

#[test]
fn a_pipe_gets_no_colour_unless_asked() {
    let project = Project::with_input();
    let program = fixture("good_atomic");
    let output = project.crashdummy(&QUICK, &program, &[]);
    assert!(!output.stdout.contains(&0x1b));
    assert!(output.stderr.is_empty(), "progress belongs on a terminal only: {output:?}");
    let output = project.crashdummy(&["--only", "run-twice", "--color", "always"], &program, &[]);
    assert!(output.stdout.contains(&0x1b));
    let output = project.crashdummy(&["--only", "run-twice", "--ascii"], &program, &[]);
    assert!(output.stdout.is_ascii(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn messages_do_not_show_the_temporary_path() {
    let project = Project::new(&[]);
    let output = project.crashdummy(&["--only", "read-only"], &fixture("prints_path_on_error"), &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<sandbox>"), "{stdout}");
    assert!(!stdout.contains("/w/") && !stdout.contains(r"\w\"), "{stdout}");
}
