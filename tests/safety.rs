//! The tested command must not reach the original directory.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Project, fixture};

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The path without links and, on Windows, without the prefix that programs reject.
fn real(path: &Path) -> PathBuf {
    let path = std::fs::canonicalize(path).unwrap();
    PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\"))
}

#[test]
fn a_program_in_the_original_directory_is_refused() {
    let project = Project::new(&[]);
    let name = format!("tool{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(fixture("writes_cwd"), project.dir.join(&name)).unwrap();
    let absolute = real(&project.dir).join(&name);
    let output = project.crashdummy(&["--only", "run-twice"], &absolute, &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let text = stderr(&output);
    assert!(text.contains("original directory") && text.contains(&name), "{text}");
    let output = project.crashdummy(&["--only", "run-twice", "--allow-outside"], &absolute, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn the_original_directory_is_recognised_through_a_link() {
    let project = Project::new(&[("real/data.txt", "precious")]);
    let link = project.dir.join("alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(project.dir.join("real"), &link).unwrap();
    #[cfg(windows)]
    assert!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &project.dir.join("real")])
            .output()
            .unwrap()
            .status
            .success()
    );
    let data = link.join("data.txt");
    let program = fixture("exits_with");
    for dir in ["alias", "real"] {
        for argument in [data.display().to_string(), format!("--out={}", data.display())] {
            let output = project.crashdummy(&["--dir", dir], &program, &["0", &argument]);
            assert_eq!(output.status.code(), Some(2), "{dir} {argument}: {output:?}");
        }
    }
    // A neighbour whose name only begins like the directory is something else.
    let other = real(&project.dir).join("real2").display().to_string();
    let output = project.crashdummy(&["--dir", "real", "--only", "run-twice"], &program, &["0", &other]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn the_repository_of_a_linked_worktree_is_out_of_reach() {
    let project = Project::new(&[("repo/a.txt", "a")]);
    let git = |dir: &str, args: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=x", "-c", "user.email=x@example.com"])
            .args(args)
            .current_dir(project.dir.join(dir))
            .output()
            .expect("git is needed for this test");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    git("repo", &["init", "--quiet"]);
    git("repo", &["add", "a.txt"]);
    git("repo", &["commit", "--quiet", "--message", "a"]);
    git("repo", &["worktree", "add", "--quiet", "../linked"]);
    std::fs::write(project.dir.join("linked/b.txt"), "b").unwrap();

    let (report, code) =
        project.report(&["--dir", "linked", "--only", "kill-torn"], Path::new("git"), &["add", "b.txt"]);
    assert_eq!(code, 3, "{report:#}");
    assert!(report["notes"].to_string().contains("no git repository"), "{report:#}");
    assert_eq!(git("linked", &["status", "--porcelain"]), "?? b.txt\n");
}

#[test]
fn messages_explain_why_a_program_is_not_found() {
    let project = Project::new(&[("sub/x", ""), ("script.sh", "echo\n")]);
    let name = format!("tool{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(fixture("exits_with"), project.dir.join(&name)).unwrap();
    for (options, program, expected) in [
        (&["--dir", "sub"][..], format!("../{name}"), "outside the tested directory"),
        (&[][..], name.clone(), "write ./tool"),
        (&[][..], "./script.sh".to_owned(), "bash ./script.sh"),
    ] {
        let output = project.crashdummy(options, Path::new(&program), &[]);
        assert_eq!(output.status.code(), Some(2), "{program}: {output:?}");
        assert!(stderr(&output).contains(expected), "{program}: {output:?}");
    }
}
