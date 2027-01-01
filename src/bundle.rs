//! `--bundle`: one folder per finding, with everything needed to see it and repeat it
//! somewhere else. Everything that goes in passes through [`Scrubber`] first.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::context::source_dir;
use crate::error::{Error, Result};
use crate::evidence::{Evidence, Seen};
use crate::model::{CheckReport, Finding, Report};
use crate::options::Options;
use crate::quote;
use crate::resolve::resolve_program;
use crate::sandbox::{Workspace, canonical, remove_tree};
use crate::scrub::{Identity, Scrubber};

/// Why nothing below `.git` is copied.
const GIT: &str = "git history names its authors and cannot be searched";

/// A larger directory is not copied into the bundle, and neither is a larger file.
const LARGEST: u64 = 50_000_000;

const PROJECT: &str = "project";

/// Fails now, before the long run, if the bundle could not be written later.
pub fn check(dir: &Path) -> Result<()> {
    let (target, temporary) = places(dir)?;
    if let Ok(found) = fs::symlink_metadata(&target) {
        let empty = found.is_dir() && fs::read_dir(&target).is_ok_and(|mut entries| entries.next().is_none());
        if !empty {
            return Err(Error::msg(format!(
                "--bundle needs a new or empty directory, and {} is not one",
                dir.display()
            )));
        }
    }
    fs::create_dir(&temporary).map_err(|e| Error::io("create", &target, &e))?;
    remove_tree(&temporary);
    Ok(())
}

/// The bundle directory, and the one it is built in.
fn places(dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let target = std::path::absolute(dir).map_err(|e| Error::io("write", dir, &e))?;
    let Some(name) = target.file_name() else {
        return Err(Error::msg(format!("--bundle cannot write to {}", dir.display())));
    };
    let mut temporary = std::ffi::OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = target.with_file_name(temporary);
    Ok((target, temporary))
}

/// Is there anything to put into a bundle?
pub fn has_findings(report: &Report) -> bool {
    report.checks.iter().any(|check| !check.findings.is_empty())
}

/// Writes the bundle if there is a finding, and names its folders in the report. Must run
/// while the workspace exists.
pub fn write(dir: &Path, report: &mut Report, options: &Options, space: &Workspace) -> Result<()> {
    if !has_findings(report) {
        return Ok(());
    }
    let (target, temporary) = places(dir)?;
    let source = canonical(&source_dir(options))?;
    let scrub = Scrubber::new(&Identity::of_this_machine(), space.root(), &source);
    fs::create_dir(&temporary).map_err(|e| Error::io("create", &temporary, &e))?;
    let mut bundle =
        Bundle { root: temporary.clone(), scrub, replaced: BTreeSet::new(), left_out: Vec::new() };
    let written = bundle.fill(report, options, &space.seed(), &source).and_then(|()| {
        // Only an empty directory can be removed.
        let _ = fs::remove_dir(&target);
        fs::rename(&temporary, &target).map_err(|e| Error::io("write", &target, &e))
    });
    if written.is_err() {
        remove_tree(&temporary);
        return written;
    }
    report.bundle = Some(target.display().to_string());
    for check in &mut report.checks {
        for (number, finding) in check.findings.iter_mut().enumerate() {
            finding.folder = Some(target.join(folder(check.id, number)).display().to_string());
        }
    }
    Ok(())
}

/// The name of the folder for a finding, counted from 0.
fn folder(check: &str, number: usize) -> String {
    format!("{check}-{}", number + 1)
}

struct Bundle {
    root: PathBuf,
    scrub: Scrubber,
    /// Files in which something was replaced.
    replaced: BTreeSet<String>,
    /// Files that are not in the bundle, and why.
    left_out: Vec<(String, &'static str)>,
}

/// What the reproduce commands need to know about the bundle.
struct Repeat {
    options: Options,
    /// Things the reader has to do or know before a command can work.
    warnings: Vec<String>,
}

impl Bundle {
    fn fill(&mut self, report: &Report, options: &Options, seed: &Path, source: &Path) -> Result<()> {
        let copied = self.project(seed)?;
        let repeat = self.repeat(options, source, copied)?;
        let mut folders = Vec::new();
        for check in &report.checks {
            for (number, finding) in check.findings.iter().enumerate() {
                let folder = folder(check.id, number);
                self.finding(&folder, check, finding, &repeat)?;
                folders.push((folder, self.scrub.text(&finding.summary)));
            }
        }
        self.report(report)?;
        self.readme(report, &repeat, &folders)
    }

    /// The directory as it was before the first run. Returns false if it is too large.
    fn project(&mut self, seed: &Path) -> Result<bool> {
        if size(seed)? > LARGEST {
            return Ok(false);
        }
        let to = self.root.join(PROJECT);
        fs::create_dir(&to).map_err(|e| Error::io("create", &to, &e))?;
        self.directory(seed, &to, PROJECT)?;
        Ok(true)
    }

    fn directory(&mut self, from: &Path, to: &Path, shown: &str) -> Result<()> {
        let mut entries = fs::read_dir(from)
            .and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
            .map_err(|e| Error::io("read", from, &e))?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if crate::interrupt::requested() {
                return Err(Error::Interrupted);
            }
            let path = entry.path();
            let name = self.scrub.text(&entry.file_name().to_string_lossy());
            let target = free(to, &name);
            let inside = format!("{shown}/{}", target.file_name().unwrap_or_default().to_string_lossy());
            let kind = entry.file_type().map_err(|e| Error::io("read", &path, &e))?;
            if entry.file_name() == ".git" {
                // Its objects are compressed, so the names in them cannot be found.
                self.left_out.push((inside, GIT));
            } else if kind.is_dir() {
                fs::create_dir(&target).map_err(|e| Error::io("create", &target, &e))?;
                self.directory(&path, &target, &inside)?;
            } else if kind.is_symlink() {
                self.link(&path, &target, inside);
            } else {
                self.file(&path, &target, inside)?;
            }
        }
        Ok(())
    }

    /// The seed only has relative links that stay inside it.
    fn link(&mut self, from: &Path, to: &Path, shown: String) {
        let made = fs::read_link(from).is_ok_and(|link| {
            let link: PathBuf = link
                .components()
                .map(|part| match part {
                    Component::Normal(name) => self.scrub.text(&name.to_string_lossy()).into(),
                    other => other.as_os_str().to_owned(),
                })
                .collect();
            #[cfg(unix)]
            return std::os::unix::fs::symlink(link, to).is_ok();
            #[cfg(windows)]
            return if from.is_dir() {
                std::os::windows::fs::symlink_dir(link, to).is_ok()
            } else {
                std::os::windows::fs::symlink_file(link, to).is_ok()
            };
        });
        if !made {
            self.left_out.push((shown, "a link that could not be recreated"));
        }
    }

    /// Copies one file, rewritten if it is text. Returns whether it is in the bundle.
    fn file(&mut self, from: &Path, to: &Path, shown: String) -> Result<bool> {
        let read = |e| Error::io("read", from, &e);
        let meta = fs::metadata(from).map_err(read)?;
        if meta.len() > LARGEST {
            self.left_out.push((shown, "larger than 50 MB"));
            return Ok(false);
        }
        let data = fs::read(from).map_err(read)?;
        let data = match Text::of(&data) {
            Some(text) => {
                let clean = self.scrub.text(&text.content);
                if clean == text.content {
                    data
                } else {
                    self.replaced.insert(shown);
                    text.encode(&clean)
                }
            }
            None if self.scrub.found_in(&data) => {
                self.left_out.push((shown, "not text, and it contains a name or a personal path"));
                return Ok(false);
            }
            None => data,
        };
        let write = |e| Error::io("write", to, &e);
        fs::write(to, data).map_err(write)?;
        // Scripts have to stay executable.
        fs::set_permissions(to, meta.permissions()).map_err(write)?;
        Ok(true)
    }

    /// The options and command as they work inside the bundle.
    fn repeat(&mut self, options: &Options, source: &Path, copied: bool) -> Result<Repeat> {
        let mut warnings = Vec::new();
        if !copied {
            warnings.push(format!(
                "The directory is larger than 50 MB and was left out. Put a copy of it at `{PROJECT}` \
                 before running a command."
            ));
        }
        let mut inside = options.clone();
        inside.dir = Some(PROJECT.into());
        inside.verify = options.verify.as_deref().map(|line| self.scrub.text(line));
        if let Some(app) = &mut inside.app {
            app.exercise = app.exercise.as_deref().map(|line| self.scrub.text(line));
            for path in &mut app.data {
                *path = self.scrub.text(&path.to_string_lossy()).into();
            }
            if !app.data.is_empty() {
                warnings.push(
                    "The settings from `--data` are private and were left out. Use your own, or leave the \
                     option out."
                        .to_owned(),
                );
            }
        }
        inside.ignore = options.ignore.iter().map(|glob| self.scrub.text(glob)).collect();
        inside.exclude = options.exclude.iter().map(|glob| self.scrub.text(glob)).collect();
        if let Some(stdin) = &options.stdin {
            let full = canonical(stdin).unwrap_or_else(|_| stdin.clone());
            inside.stdin = Some(match full.strip_prefix(source) {
                Ok(relative) if copied && self.root.join(PROJECT).join(relative).is_file() => {
                    Path::new(PROJECT).join(relative)
                }
                _ => {
                    if !self.file(&full, &self.root.join("stdin"), "stdin".to_owned())? {
                        warnings.push("The file for `--stdin` was left out; add it as `stdin`.".to_owned());
                    }
                    "stdin".into()
                }
            });
        }
        let original = options.command_text();
        inside.command = original
            .iter()
            // With `--allow-outside`, an argument may point into the directory itself.
            .map(|arg| self.scrub.text(arg).replace("<project>", ".").into())
            .collect();
        if inside.command_text() != original {
            warnings.push(
                "Paths or names in the command were replaced. Where it says `~`, `<sandbox>` or `user`, \
                 fill in what is right on your machine."
                    .to_owned(),
            );
        }
        let program = inside.command_text()[0].clone();
        let below_project = Path::new(&program).is_relative() && program.contains(['/', '\\']);
        if copied && below_project && resolve_program(&program, &self.root.join(PROJECT)).is_none() {
            warnings.push(format!(
                "The program `{program}` is not in `{PROJECT}` (see what was left out), so put it there first."
            ));
        }
        Ok(Repeat { options: inside, warnings })
    }

    fn finding(
        &mut self,
        folder: &str,
        check: &CheckReport,
        finding: &Finding,
        repeat: &Repeat,
    ) -> Result<()> {
        let dir = self.root.join(folder);
        fs::create_dir(&dir).map_err(|e| Error::io("create", &dir, &e))?;
        let missing = Evidence { check: check.id.to_owned(), ..Evidence::default() };
        let evidence = finding.evidence.as_ref().unwrap_or(&missing);
        let files = self.files(folder, &dir, &evidence.seen)?;
        let log = self.log(finding, &evidence.seen);
        put(&dir.join("log.txt"), &log)?;

        let mut text = format!(
            "# {folder}: {}\n\n{} ({}, {})\n\n",
            check.title,
            self.scrub.text(&finding.summary),
            check.verdict.label(),
            check.severity.label()
        );
        if let Some(moment) = evidence.seen.moment {
            text += &format!("The command was killed {moment} ms after it started.\n\n");
        }
        for detail in &finding.details {
            text += &format!("- {}\n", self.scrub.text(detail));
        }
        text += &format!(
            "\n## Reproduce\n\nRun this inside the bundle directory:\n\n```\n{}\n```\n\n## Files\n\n",
            command(&repeat.options, evidence)
        );
        text += if evidence.seen.runs.is_empty() {
            "This check does not keep its runs; `log.txt` repeats what it reported.\n"
        } else {
            "`log.txt` has the output of the runs.\n"
        };
        text += &files;
        put(&dir.join("README.md"), &text)
    }

    /// Copies the affected files and describes them.
    fn files(&mut self, folder: &str, dir: &Path, seen: &Seen) -> Result<String> {
        let mut text = String::new();
        for saved in &seen.files {
            let path = self.scrub.text(&saved.path);
            if path.split('/').any(|part| part == ".git") {
                self.left_out.push((format!("{folder}: {path}"), GIT));
                text += &format!("- `{path}`: left out\n");
                continue;
            }
            let versions = [
                ("broken", &saved.broken, true),
                (
                    "after-rerun",
                    &saved.after_rerun,
                    saved.after_rerun.is_some() || (seen.runs.len() > 1 && seen.moment.is_some()),
                ),
                ("intact", &saved.intact, true),
            ];
            let mut states = Vec::new();
            for (version, copy, applies) in versions {
                if !applies {
                    continue;
                }
                let Some(copy) = copy else {
                    states.push(format!("no `{version}` file"));
                    continue;
                };
                // The path comes from the tested command; keep it inside the folder.
                let relative: PathBuf =
                    path.split('/').filter(|part| !matches!(*part, "" | "." | "..")).collect();
                let to = dir.join(version).join(relative);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(|e| Error::io("create", parent, &e))?;
                }
                if self.file(copy, &to, format!("{folder}/{version}/{path}"))? {
                    states.push(format!("`{version}/{path}`"));
                } else {
                    states.push(format!("`{version}` left out"));
                }
            }
            text += &format!("- `{path}`: {}\n", states.join(", "));
        }
        if !text.is_empty() {
            text.insert_str(
                0,
                "\n`broken` is as found after the kill or the runs, `after-rerun` after running the command \
                 once more, `intact` after a normal run. No file means there was no regular file there.\n\n",
            );
        }
        Ok(text)
    }

    fn log(&self, finding: &Finding, seen: &Seen) -> String {
        let mut log = String::new();
        for run in &seen.runs {
            for (stream, data) in [("stdout", &run.stdout), ("stderr", &run.stderr)] {
                log += &format!("==== {}: {stream} ====\n", run.title);
                log += &self.scrub.text(&printed(data));
                if !log.ends_with('\n') {
                    log.push('\n');
                }
            }
        }
        if seen.runs.is_empty() {
            log += "==== reported ====\n";
            for line in std::iter::once(&finding.summary).chain(&finding.details) {
                log += &self.scrub.text(line);
                log.push('\n');
            }
        }
        log
    }

    /// The report as `--json` prints it, with every string scrubbed.
    fn report(&self, report: &Report) -> Result<()> {
        let failed = |e| Error::msg(format!("cannot write the report as JSON: {e}"));
        let mut value = serde_json::to_value(report).map_err(failed)?;
        self.strings(&mut value);
        let json = serde_json::to_string_pretty(&value).map_err(failed)?;
        put(&self.root.join("report.json"), &(json + "\n"))
    }

    fn strings(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) => *text = self.scrub.text(text),
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| self.strings(item)),
            serde_json::Value::Object(map) => map.values_mut().for_each(|item| self.strings(item)),
            _ => {}
        }
    }

    fn readme(&self, report: &Report, repeat: &Repeat, folders: &[(String, String)]) -> Result<()> {
        let mut text = format!(
            "# crashdummy failure bundle\n\n\
             What crashdummy {} found on {} when it tested this command:\n\n```\n{}\n```\n\n",
            report.version,
            report.platform,
            quote::line(repeat.options.command_text())
        );
        for (folder, summary) in folders {
            text += &format!("- [{folder}]({folder}/README.md): {summary}\n");
        }
        text += &format!(
            "\n## Reproduce\n\nInstall crashdummy {} on the same kind of system, go into this directory and run \
             the command from the folder of a finding. `{PROJECT}` is the tested directory as it was before the \
             first run. Findings of the kill checks and of two instances depend on timing.\n",
            report.version
        );
        for warning in &repeat.warnings {
            text += &format!("\n**{warning}**\n");
        }
        text += "\n## Before you share this\n\n\
                 The directories, the user name and the computer name of the machine were replaced; a name inside \
                 a longer word stays. Nothing else is recognised: look through the files for passwords, keys and \
                 other private data. Compressed or encoded content (archives, images, documents) is not looked \
                 into.\n";
        if !self.replaced.is_empty() {
            text += "\nSomething was replaced in these files, so sizes and behaviour may differ:\n\n";
            for path in &self.replaced {
                text += &format!("- `{path}`\n");
            }
        }
        if !self.left_out.is_empty() {
            text += "\nLeft out:\n\n";
            for (path, why) in &self.left_out {
                text += &format!("- `{path}`: {why}\n");
            }
        }
        put(&self.root.join("README.md"), &text)
    }
}

/// `crashdummy --only <id> <extra> --dir project ... -- <command>`
fn command(options: &Options, evidence: &Evidence) -> String {
    let mut words = vec!["crashdummy".to_owned(), "--only".to_owned(), evidence.check.clone()];
    words.extend(evidence.args.iter().cloned());
    words.extend(options.shared_args());
    words.push("--".to_owned());
    words.extend(options.command_text());
    quote::line(words)
}

fn put(path: &Path, text: &str) -> Result<()> {
    fs::write(path, text).map_err(|e| Error::io("write", path, &e))
}

/// A path for `name` in `dir`; two names may be the same once scrubbed.
fn free(dir: &Path, name: &str) -> PathBuf {
    let mut path = dir.join(name);
    let mut number = 2;
    while fs::symlink_metadata(&path).is_ok() {
        path = dir.join(format!("{number}-{name}"));
        number += 1;
    }
    path
}

/// Bytes of all files below `dir`, without `.git`.
fn size(dir: &Path) -> Result<u64> {
    let read = |e| Error::io("read", dir, &e);
    let mut total = 0;
    for entry in fs::read_dir(dir).map_err(read)? {
        let entry = entry.map_err(read)?;
        let kind = entry.file_type().map_err(read)?;
        if kind.is_dir() && entry.file_name() != ".git" {
            total += size(&entry.path())?;
        } else if kind.is_file() {
            total += entry.metadata().map_err(read)?.len();
        }
    }
    Ok(total)
}

/// Output of a program as text. Dropping zero bytes turns UTF-16 without a mark into
/// something that can be read and scrubbed.
fn printed(data: &[u8]) -> String {
    match Text::of(data) {
        Some(text) => text.content,
        None => String::from_utf8_lossy(data).replace('\0', ""),
    }
}

/// A file that can be rewritten: UTF-8, or UTF-16 with a byte order mark.
struct Text {
    content: String,
    /// `None` for UTF-8.
    wide: Option<fn([u8; 2]) -> u16>,
}

impl Text {
    fn of(data: &[u8]) -> Option<Self> {
        let wide: Option<fn([u8; 2]) -> u16> = match data {
            [0xFF, 0xFE, ..] => Some(u16::from_le_bytes),
            [0xFE, 0xFF, ..] => Some(u16::from_be_bytes),
            _ => None,
        };
        let content = match wide {
            Some(unit) if data.len() & 1 == 0 => {
                let units: Vec<u16> = data.as_chunks::<2>().0.iter().map(|&pair| unit(pair)).collect();
                String::from_utf16(&units).ok()?
            }
            Some(_) => return None,
            None if data.contains(&0) => return None,
            None => std::str::from_utf8(data).ok()?.to_owned(),
        };
        Some(Text { content, wide })
    }

    /// The byte order mark is part of the content, so it comes back by itself.
    fn encode(&self, content: &str) -> Vec<u8> {
        match self.wide {
            None => content.as_bytes().to_vec(),
            Some(unit) => {
                let little = unit([1, 0]) == 1;
                let bytes = |u: u16| if little { u.to_le_bytes() } else { u.to_be_bytes() };
                content.encode_utf16().flat_map(bytes).collect()
            }
        }
    }
}
