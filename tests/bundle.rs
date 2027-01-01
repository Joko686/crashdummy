//! `--bundle`: a folder per finding that works without the original directory and does
//! not name the user.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{Project, fixture};

/// Copies a fixture into the project, so that it can be called as `./name`.
fn bring(project: &Project, name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    fs::copy(fixture(name), project.dir.join(file)).unwrap();
    PathBuf::from(format!("./{name}"))
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The command in the README of a folder, run inside the bundle by a shell.
fn reproduce(bundle: &Path, folder: &str) -> Output {
    let readme = read(&bundle.join(folder).join("README.md"));
    let line = readme.split("```").nth(1).unwrap().trim();
    assert!(line.starts_with("crashdummy --only "), "{line}");
    let tool = Path::new(env!("CARGO_BIN_EXE_crashdummy")).parent().unwrap().to_owned();
    let old = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(std::iter::once(tool).chain(std::env::split_paths(&old))).unwrap();
    #[cfg(windows)]
    let mut shell = {
        use std::os::windows::process::CommandExt;
        let mut shell = Command::new("cmd");
        shell.arg("/C").raw_arg(line);
        shell
    };
    #[cfg(unix)]
    let mut shell = {
        let mut shell = Command::new("sh");
        shell.args(["-c", line]);
        shell
    };
    shell.current_dir(bundle).env("PATH", path).output().unwrap()
}

#[test]
fn a_failure_can_be_repeated_without_the_original_directory() {
    for (id, name) in [("kill-torn", "writes_in_place"), ("kill-recover", "stale_lock")] {
        let out = Project::new(&[]);
        let bundle = out.dir.join("bundle");
        let folder = format!("{id}-1");
        {
            let project = Project::new(&[]);
            let program = bring(&project, name);
            // A program built here may name the builder's home directory, as debug builds
            // on Linux do, and would then be left out. So pretend to be somebody else.
            let output = Command::new(env!("CARGO_BIN_EXE_crashdummy"))
                .args(["--only", id, "--bundle"])
                .arg(&bundle)
                .arg("--")
                .arg(&program)
                .current_dir(&project.dir)
                .envs(["USERNAME", "USER", "LOGNAME"].map(|name| (name, USER)))
                .envs(["HOME", "USERPROFILE"].map(|name| (name, out.dir.join(USER))))
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
            assert!(stderr(&output).contains("bundle written to"), "{}", stderr(&output));
        } // The project is gone now.

        let finding = bundle.join(&folder);
        let readme = read(&finding.join("README.md"));
        assert!(readme.contains("killed "), "{readme}");
        assert!(read(&finding.join("log.txt")).contains("==== the killed run: stdout ===="));
        if id == "kill-torn" {
            let intact = read(&finding.join("intact/out.txt"));
            let broken = read(&finding.join("broken/out.txt"));
            assert!(broken.len() < intact.len() && intact.starts_with(&broken), "{broken:?}");
        } else {
            assert!(finding.join("broken/app.lock").is_file(), "{readme}");
            assert!(read(&finding.join("log.txt")).contains("another instance is running"));
        }

        let again = reproduce(&bundle, &folder);
        let shown = String::from_utf8_lossy(&again.stdout);
        assert_eq!(again.status.code(), Some(1), "{shown}{}", stderr(&again));
        assert!(shown.contains("FAIL"), "{shown}");
    }
}

#[test]
fn checks_without_kills_get_their_folders_too() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    let project = Project::new(&[("app.log", "start\n")]);
    let program = bring(&project, "appends");
    // `path-spaces` does not keep its runs.
    let splits = bring(&project, "splits_path");
    let options = ["--only", "run-twice", "--bundle", bundle.to_str().unwrap()];
    project.crashdummy(&options, &program, &[]);
    assert!(read(&bundle.join("run-twice-1/intact/log.txt")).starts_with("ran"));
    assert!(read(&bundle.join("run-twice-1/broken/log.txt")).starts_with("ran\nran"));
    assert!(read(&bundle.join("run-twice-1/log.txt")).contains("the second run"));

    let other = out.dir.join("other");
    let options = ["--only", "path-spaces", "--bundle", other.to_str().unwrap()];
    project.crashdummy(&options, &splits, &[]);
    assert!(read(&other.join("path-spaces-1/log.txt")).starts_with("==== reported ===="));
    assert!(read(&other.join("path-spaces-1/README.md")).contains("does not keep its runs"));
}

#[test]
fn without_a_finding_nothing_is_written() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    let options = ["--only", "run-twice", "--bundle", bundle.to_str().unwrap()];
    let output = Project::with_input().crashdummy(&options, &fixture("good_atomic"), &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("no bundle was written"), "{}", stderr(&output));
    assert_eq!(out.files(), [""; 0]);
}

#[test]
fn a_directory_that_is_in_use_is_refused_before_the_test() {
    let out = Project::new(&[("used/file", "x"), ("plain", "x")]);
    for name in ["used", "plain", "no/parent"] {
        let bundle = out.dir.join(name);
        let options = ["--only", "run-twice", "--bundle", bundle.to_str().unwrap()];
        let output = Project::new(&[]).crashdummy(&options, &fixture("appends"), &[]);
        assert_eq!(output.status.code(), Some(2), "{name}: {}", stderr(&output));
        assert_eq!(output.stdout, b"", "{name}");
    }
    assert_eq!(out.files(), ["plain", "used"]);

    // An empty one is fine.
    let empty = out.dir.join("empty");
    fs::create_dir(&empty).unwrap();
    let options = ["--only", "run-twice", "--bundle", empty.to_str().unwrap()];
    Project::new(&[]).crashdummy(&options, &fixture("appends"), &[]);
    assert!(empty.join("report.json").is_file());
    assert_eq!(out.files(), ["empty", "plain", "used"]);
}

#[test]
fn a_large_directory_is_left_out() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    let project = Project::new(&[]);
    fs::File::create(project.dir.join("big")).unwrap().set_len(50_000_001).unwrap();
    let options = ["--only", "run-twice", "--bundle", bundle.to_str().unwrap()];
    project.crashdummy(&options, &fixture("appends"), &[]);
    assert!(!bundle.join("project").exists());
    assert!(read(&bundle.join("README.md")).contains("larger than 50 MB"));
    assert!(bundle.join("run-twice-1/broken/log.txt").is_file());
}

const USER: &str = "zyxquor";
const COMPUTER: &str = "vexbox9";

/// Every place below `dir` where a name appears: in a path, or in the bytes of a file.
fn mentions(dir: &Path, root: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let mut haystacks =
            vec![path.strip_prefix(root).unwrap().to_string_lossy().into_owned().into_bytes()];
        if path.is_dir() {
            mentions(&path, root, found);
        } else {
            haystacks.push(fs::read(&path).unwrap());
        }
        for name in [USER, COMPUTER] {
            let narrow = name.as_bytes().to_vec();
            let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for haystack in &haystacks {
                let lower = haystack.to_ascii_lowercase();
                if [&narrow, &wide].iter().any(|n| lower.windows(n.len()).any(|w| w == n.as_slice())) {
                    found.push(format!("{name} in {}", path.display()));
                }
            }
        }
    }
}

#[test]
fn nothing_in_a_bundle_names_the_user_or_the_computer() {
    let base = Project::new(&[]);
    let home = base.dir.join("homes").join(USER);
    let project = home.join(format!("{USER}-app"));
    let shown = home.display().to_string();
    let forward = shown.replace('\\', "/");
    // Windows and macOS do not care about the case of names.
    let loud = if cfg!(any(windows, target_os = "macos")) { USER.to_uppercase() } else { USER.to_owned() };
    let mut text = format!(
        "{USER} {loud} {COMPUTER}\n{shown}\n{forward}\n{}\nfile:///{}\n",
        shown.replace('\\', r"\\"),
        forward.replace(' ', "%20").replace(':', "%3A"),
    );
    if let Some((drive, rest)) = forward.split_once(':') {
        text += &format!("/{}{rest}\n", drive.to_lowercase());
    }
    let utf16: Vec<u8> = format!("\u{feff}{text}").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut binary = vec![0, 1, 2];
    binary.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    let files: [(String, Vec<u8>); 6] = [
        (format!("{USER}.ini"), text.clone().into_bytes()),
        (format!("{USER} files/wide.txt"), utf16),
        ("data.bin".into(), binary),
        ("narrow.bin".into(), [&[0][..], USER.as_bytes()].concat()),
        (".git/config".into(), format!("name = {USER}\n").into_bytes()),
        ("../typed.txt".into(), text.clone().into_bytes()),
    ];
    for (name, content) in &files {
        let path = project.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let program = format!("writes_my_name{}", std::env::consts::EXE_SUFFIX);
    fs::copy(fixture("writes_my_name"), home.join(&program)).unwrap();

    let bundle = base.dir.join("bundle");
    let mut command = Command::new(env!("CARGO_BIN_EXE_crashdummy"));
    command
        .args(["--only", "kill-torn", "--stdin", "../typed.txt", "--bundle"])
        .arg(&bundle)
        .arg("--")
        .arg(home.join(&program))
        .current_dir(&project);
    for (name, value) in [("USERNAME", USER), ("USER", USER), ("LOGNAME", USER)] {
        command.env(name, value);
    }
    command.env("COMPUTERNAME", COMPUTER).env("HOSTNAME", COMPUTER);
    let output = command.env("HOME", &home).env("USERPROFILE", &home).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));

    let mut found = Vec::new();
    mentions(&bundle, &bundle, &mut found);
    assert!(found.is_empty(), "{found:#?}");

    // The content is there, only without the names.
    assert!(read(&bundle.join("project/user.ini")).contains("user user computer\n~"));
    assert!(bundle.join("project/user files/wide.txt").is_file());
    assert!(bundle.join("stdin").is_file());
    assert!(read(&bundle.join("kill-torn-1/intact/out-user.txt")).starts_with("row 0 of user in ~"));
    assert!(bundle.join("kill-torn-1/broken/out-user.txt").is_file());
    let log = read(&bundle.join("kill-torn-1/log.txt"));
    assert!(log.contains("user@computer home ~"), "{log}");
    let readme = read(&bundle.join("README.md"));
    for left_out in ["project/data.bin", "project/narrow.bin", "project/.git"] {
        assert!(readme.contains(left_out), "{readme}");
        assert!(!bundle.join(left_out).exists(), "{left_out}");
    }
    assert!(readme.contains("Paths or names in the command were replaced"), "{readme}");
}
