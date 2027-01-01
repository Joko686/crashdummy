//! `--app`: starting, recognising as ready and ending programs that keep running.

mod common;

use std::net::TcpListener;

use common::{Project, fixture};
use serde_json::Value;

/// A port that nobody uses.
fn free_port() -> String {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string()
}

/// Starts the server fixture with this fault and returns the report and the exit code.
fn server(fault: &str, options: &[&str]) -> (Value, i32) {
    let port = free_port();
    let ready = format!("port:{port}");
    let mut all = vec!["--ready", &ready, "--only", "app-stop"];
    all.extend(options);
    Project::new(&[]).report(&all, &fixture("app_server"), &[fault, &port])
}

fn check(report: &Value) -> (&str, String) {
    let check = &report["checks"][0];
    (check["verdict"].as_str().unwrap_or_else(|| panic!("{report:#}")), check.to_string())
}

#[test]
fn a_server_gets_ready_and_ends() {
    let (report, code) = server("good", &[]);
    assert_eq!(check(&report).0, "pass", "{report:#}");
    assert_eq!(code, 0);
    assert!(report["baseline"]["ready"].as_str().unwrap().starts_with("port "), "{report:#}");
    assert_eq!(report["runs"], 4, "{report:#}");
    assert_eq!(report["notes"], serde_json::json!([]), "{report:#}");
}

#[test]
fn a_text_or_a_file_can_show_that_it_is_ready() {
    let app = fixture("app_server");
    let settings = if cfg!(windows) {
        "~/AppData/Roaming/.app_server/settings.json"
    } else {
        "~/.app_server/settings.json"
    };
    for sign in ["text:listening on".to_owned(), format!("file:{settings}")] {
        let port = free_port();
        let (report, code) =
            Project::new(&[]).report(&["--ready", &sign, "--only", "app-stop"], &app, &["good", &port]);
        assert_eq!(code, 0, "{sign}: {report:#}");
    }
}

#[test]
fn processes_that_stay_behind_are_found_and_ended() {
    let (report, code) = server("leaves-child", &[]);
    let (verdict, text) = check(&report);
    assert_eq!((verdict, code), ("fail", 1), "{report:#}");
    assert!(text.contains("left app_server"), "{text}");
    assert_eq!(report["rating"]["stars"], 0.0);
}

#[test]
fn a_bundle_holds_the_reproduce_command() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    server("leaves-child", &["--bundle", bundle.to_str().unwrap()]);
    let readme = std::fs::read_to_string(bundle.join("app-stop-1/README.md")).unwrap();
    assert!(readme.contains("crashdummy --only app-stop --dir project --ready port:"), "{readme}");
}

#[test]
fn an_app_that_does_not_listen_is_found() {
    let (report, _) = server("deaf", &["--stop-timeout", "1"]);
    let (verdict, text) = check(&report);
    assert_eq!(verdict, "fail", "{report:#}");
    assert!(text.contains("still running"), "{text}");
    assert!(text.contains("--stop-timeout 1"), "the reproduce command has to keep it: {text}");
}

#[test]
fn an_app_that_is_never_ready_is_not_rated() {
    let (report, code) = server("never-ready", &["--timeout", "1"]);
    assert_eq!(code, 3, "{report:#}");
    let problem = report["baseline"]["problem"].as_str().unwrap();
    assert!(problem.contains("not ready in time: port "), "{problem}");
}

#[test]
fn an_app_that_ends_by_itself_is_not_rated() {
    let (report, code) = server("quits", &[]);
    assert_eq!(code, 3, "{report:#}");
    assert!(report["baseline"]["problem"].as_str().unwrap().contains("ended by itself"), "{report:#}");
}

#[test]
fn the_app_is_used_as_told_and_the_result_is_checked() {
    let port = free_port();
    let (app, ready) = (fixture("app_server"), format!("port:{port}"));
    let exercise = format!("\"{}\" use {port} somebody", app.display());
    let verify = if cfg!(windows) {
        r#"findstr somebody "%APPDATA%\.app_server\settings.json""#
    } else {
        r#"grep somebody "$HOME/.app_server/settings.json""#
    };
    let run = |exercise: &str| {
        let options = ["--ready", &ready, "--only", "app-stop", "--use", exercise, "--verify", verify];
        Project::new(&[]).report(&options, &app, &["good", &port])
    };
    let (report, code) = run(&exercise);
    assert_eq!(code, 0, "{report:#}");
    let (report, code) = run("exit 0");
    assert_eq!(code, 3, "{report:#}");
    assert!(report["baseline"]["problem"].as_str().unwrap().contains("verify command"), "{report:#}");
}

/// All checks for the server with this fault, which a client uses as well.
fn all_checks(fault: &str, options: &[&str]) -> Value {
    let port = free_port();
    let (app, ready) = (fixture("app_server"), format!("port:{port}"));
    let exercise = format!("\"{}\" use {port} somebody", app.display());
    let mut all = vec!["--ready", &ready, "--use", &exercise, "--kills", "4"];
    all.extend(options);
    let (report, _) = Project::new(&[]).report(&all, &app, &[fault, &port]);
    assert_eq!(report["baseline"]["problem"], Value::Null, "{report:#}");
    report
}

fn verdict<'a>(report: &'a Value, id: &str) -> &'a str {
    let checks = report["checks"].as_array().unwrap();
    checks.iter().find(|check| check["id"] == id).unwrap()["verdict"].as_str().unwrap()
}

#[test]
fn an_app_without_faults_gets_five_stars() {
    let report = all_checks("good", &[]);
    for check in report["checks"].as_array().unwrap() {
        assert_eq!(check["verdict"], "pass", "{check:#}");
    }
    assert_eq!(report["rating"]["stars"], 5.0);
    assert_eq!(report["notes"], serde_json::json!([]), "{report:#}");
}

#[test]
fn a_lock_that_stays_behind_is_found() {
    let report = all_checks("stale-lock", &["--only", "app-restart,app-data"]);
    assert_eq!(verdict(&report, "app-restart"), "fail", "{report:#}");
    let text = report.to_string();
    assert!(text.contains("already running"), "{text}");
    // Which kills hit depends on how fast the computer is, but each belongs to a phase.
    let (_, moments) = text.split_once("--kill-at ").unwrap();
    assert!(
        ["first+", "start+", "idle+", "use+", "stop+"].iter().any(|phase| moments.starts_with(phase)),
        "{text}"
    );
}

#[test]
fn settings_that_are_cut_off_are_found() {
    let report = all_checks("torn", &["--only", "app-restart"]);
    assert_eq!(verdict(&report, "app-restart"), "fail", "{report:#}");
    assert!(report.to_string().contains("damaged settings"), "{report:#}");
}

#[test]
fn settings_that_are_silently_reset_are_found() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    let report =
        all_checks("resets", &["--only", "app-restart,app-data", "--bundle", bundle.to_str().unwrap()]);
    assert_eq!(verdict(&report, "app-restart"), "pass", "{report:#}");
    assert_eq!(verdict(&report, "app-data"), "fail", "{report:#}");
    assert!(report.to_string().contains("name = somebody"), "{report:#}");
    let read = |version: &str| {
        let home = bundle.join("app-data-1").join(version).join("~");
        let dir = if cfg!(windows) { home.join("AppData/Roaming") } else { home };
        std::fs::read_to_string(dir.join(".app_server/settings.json")).unwrap()
    };
    assert!(read("intact").contains("somebody"));
    assert!(!read("broken").contains("starts"), "{}", read("broken"));
    assert!(read("after-rerun").contains("nobody"));
}

#[test]
fn trouble_with_a_second_instance_is_found() {
    for (fault, expected) in [("gives-way", "fail"), ("clashes", "warn")] {
        let report = all_checks(fault, &["--only", "app-twice"]);
        assert_eq!(verdict(&report, "app-twice"), expected, "{fault}: {report:#}");
    }
}

/// A home directory with settings, as a user would have them.
fn user() -> (Project, std::path::PathBuf) {
    let dir = if cfg!(windows) { "AppData/Roaming/.app_server" } else { ".app_server" };
    let settings = format!("{dir}/settings.json");
    let text = "{\n  \"theme\": \"pink\",\n  \"name\": \"the owner\",\n  \"starts\": 7\n}\n";
    let home =
        Project::new(&[(&settings, text), ("AppData/Local/x", "x"), ("AppData/LocalLow/game/save", "x")]);
    let settings = home.dir.join(settings);
    (home, settings)
}

/// crashdummy, started by that user.
fn as_user(home: &Project) -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_crashdummy"));
    command.env("HOME", &home.dir).env("USERPROFILE", &home.dir);
    command
        .env("APPDATA", home.dir.join("AppData/Roaming"))
        .env("LOCALAPPDATA", home.dir.join("AppData/Local"));
    command.env_remove("XDG_CONFIG_HOME").env_remove("XDG_DATA_HOME").env_remove("XDG_STATE_HOME");
    command
}

#[test]
fn real_settings_are_used_as_a_copy_and_stay_byte_identical() {
    let (home, settings) = user();
    let before = std::fs::read(&settings).unwrap();
    let port = free_port();
    let verify = if cfg!(windows) {
        r#"findstr /C:"the owner" "%APPDATA%\.app_server\settings.json""#
    } else {
        r#"grep "the owner" "$HOME/.app_server/settings.json""#
    };
    let project = Project::new(&[]);
    let output = as_user(&home)
        .args(["--json", "--ready", &format!("port:{port}"), "--verify", verify])
        .args(["--only", "app-restart,app-data", "--kills", "2", "--data"])
        .arg(settings.parent().unwrap())
        .arg("--")
        .arg(fixture("app_server"))
        .args(["stubborn", &port])
        .env("REAL_SETTINGS", &settings)
        .current_dir(&project.dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{said}{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(std::fs::read(&settings).unwrap(), before);
    assert_eq!(std::fs::read_dir(settings.parent().unwrap()).unwrap().count(), 1);
    let expected: &[&str] = if cfg!(windows) { &["AppData"] } else { &[".app_server", "AppData"] };
    assert_eq!(home.files(), expected);
}

#[test]
fn data_outside_the_home_directory_is_refused() {
    let (home, _) = user();
    let project = Project::new(&[("elsewhere", "x")]);
    for path in [project.dir.join("elsewhere"), home.dir.clone()] {
        let output = as_user(&home)
            .args(["--ready", "port:1", "--data"])
            .arg(path)
            .arg("--")
            .arg(fixture("app_server"))
            .current_dir(&project.dir)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("is not in your home directory"), "{said}");
    }
}

#[test]
fn a_port_that_is_in_use_is_refused() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let output = Project::new(&[]).crashdummy(
        &["--ready", &format!("port:{port}")],
        &fixture("app_server"),
        &["good", &port],
    );
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("already in use"), "{said}");
}

#[test]
fn checks_of_the_other_kind_are_explained() {
    for (options, reason) in [
        (&["--only", "app-stop"][..], "only for apps"),
        (&["--ready", "port:1", "--only", "run-twice"], "not a check for apps"),
    ] {
        let output = Project::new(&[]).crashdummy(options, &fixture("quick"), &[]);
        assert_eq!(output.status.code(), Some(2));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains(reason), "{said}");
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    fn window(fault: &[&str], options: &[&str]) -> (Value, i32) {
        let mut all = vec!["--app", "--only", "app-stop"];
        all.extend(options);
        Project::new(&[]).report(&all, &fixture("app_window"), fault)
    }

    #[test]
    fn a_desktop_app_gets_ready_and_ends() {
        let (report, code) = window(&[], &[]);
        assert_eq!(code, 0, "{report:#}");
        assert_eq!(report["baseline"]["ready"], "window \"Fixture app\"");
        assert!(check(&report).1.contains("closing its window"), "{report:#}");
    }

    /// Windows lets the app delete such files, though not change them.
    #[test]
    fn a_deleted_file_in_locallow_ends_the_test() {
        let (home, _) = user();
        let file = home.dir.join("AppData/LocalLow/game/save");
        // As it is for the real one. The directory matters as well.
        for path in ["AppData/LocalLow", "AppData/LocalLow/game", "AppData/LocalLow/game/save"] {
            let path = home.dir.join(path);
            let level = if path.is_dir() { "(OI)(CI)L" } else { "L" };
            let mut icacls = std::process::Command::new("icacls");
            assert!(icacls.arg(path).args(["/setintegritylevel", level]).output().unwrap().status.success());
        }
        let port = free_port();
        let output = as_user(&home)
            .args(["--ready", &format!("port:{port}"), "--"])
            .arg(fixture("app_server"))
            .args(["stubborn", &port])
            .env("REAL_LOW", &file)
            .current_dir(&home.dir)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{said}");
        assert!(said.contains("may not be safe") && said.contains("save was deleted"), "{said}");
    }

    #[test]
    fn a_dialog_that_blocks_the_window_is_closed_before() {
        let (report, code) = window(&["welcomes"], &[]);
        assert_eq!(code, 0, "{report:#}");
        assert!(check(&report).1.contains("closing its window"), "{report:#}");
    }

    #[test]
    fn a_question_instead_of_the_end_is_named() {
        let (report, code) = window(&["asks"], &["--stop-timeout", "1"]);
        assert_eq!(code, 1, "{report:#}");
        assert!(check(&report).1.contains("Save changes?"), "{report:#}");
    }

    #[test]
    fn going_on_without_a_window_may_be_intended() {
        let (report, _) = window(&["hides"], &["--stop-timeout", "1"]);
        assert_eq!(check(&report).0, "warn", "{report:#}");
    }

    #[test]
    fn a_message_box_is_not_the_app() {
        let (report, code) = window(&["complains"], &["--timeout", "2"]);
        assert_eq!(code, 3, "{report:#}");
        let problem = report["baseline"]["problem"].as_str().unwrap();
        assert!(problem.contains("open: \"Error\""), "{problem}");
    }
}
