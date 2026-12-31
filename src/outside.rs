//! Keeps the tested command away from the original directory. It is going to be killed
//! while it writes, so it must only ever see the copy.

use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};
use crate::options::Options;
use crate::resolve::{Missing, find_program};
use crate::sandbox::canonical;

/// Variables that lead git to a repository elsewhere. They are set inside git hooks.
pub const GIT_LOCATION: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// Checks the command before anything is copied, so that a typo is answered at once.
pub fn check_command(options: &Options, source: &Path) -> Result<()> {
    let name = options.command[0].to_string_lossy();
    if !Path::new(&*name).is_absolute() && leaves(Path::new(&*name)) {
        return Err(Error::msg(format!(
            "'{name}' is outside the tested directory, and only that directory is copied\n\
             use the full path of the program, or test a directory that contains it with --dir"
        )));
    }
    find_program(&name, source).map_err(|missing| match missing {
        Missing::Program => Error::msg(format!("command not found: {name}")),
        Missing::Prefix => Error::msg(format!(
            "command not found: {name}\nto run the file in the tested directory, write ./{name}"
        )),
        Missing::Interpreter => Error::msg(format!(
            "'{name}' is not a program that this system can start\n\
             put its interpreter in front of it, for example: bash {name}"
        )),
    })?;
    if options.allow_outside {
        return Ok(());
    }
    let guard = Guard::new(source);
    if Path::new(&*name).is_absolute()
        && let Ok(real) = canonical(Path::new(&*name))
        && let Ok(inside) = real.strip_prefix(source)
    {
        let inside = Path::new(".").join(inside);
        return Err(Error::msg(format!(
            "'{name}' is in the original directory, and a script there may well work on your real files\n\
             start the copy with {}, or pass --allow-outside if that is fine",
            inside.display()
        )));
    }
    match options.command_text().iter().skip(1).find(|arg| guard.is_named_in(arg)) {
        None => Ok(()),
        Some(arg) => Err(Error::msg(format!(
            "the argument '{arg}' points to the original directory, so runs would work on your real files\n\
             use a path relative to the tested directory, or pass --allow-outside if that is fine"
        ))),
    }
}

/// Does a relative path climb out of its directory?
fn leaves(path: &Path) -> bool {
    let mut depth = 0;
    path.components().any(|component| {
        match component {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            _ => {}
        }
        depth < 0
    })
}

struct Guard {
    source: PathBuf,
    /// The directory as the user may have written it, for example through a link.
    spellings: Vec<String>,
}

impl Guard {
    fn new(source: &Path) -> Self {
        let mut spellings = vec![plain(&source.to_string_lossy())];
        let current = [std::env::current_dir().ok(), std::env::var_os("PWD").map(PathBuf::from)];
        for path in current.into_iter().flatten() {
            if canonical(&path).is_ok_and(|real| real == source) {
                spellings.push(plain(&path.to_string_lossy()));
            }
        }
        // The root directory is part of every path.
        spellings.retain(|text| text.len() >= 3);
        Guard { source: source.to_owned(), spellings }
    }

    /// Looks for the path as text, for example within a script, and for other ways to
    /// write it, such as links and short names.
    fn is_named_in(&self, arg: &str) -> bool {
        let text = plain(arg);
        let as_text = self.spellings.iter().any(|path| {
            text.match_indices(path.as_str()).any(|(at, _)| {
                // `/x/project` is not the beginning of `/x/project2`.
                !text[at + path.len()..].starts_with(|c: char| c.is_alphanumeric() || "-_.".contains(c))
            })
        });
        // `--out=/x/project/y` holds a path as well.
        let value = arg.split_once('=').map(|(_, value)| value);
        as_text || [Some(arg), value].into_iter().flatten().any(|path| self.leads_here(Path::new(path)))
    }

    fn leads_here(&self, path: &Path) -> bool {
        path.is_absolute()
            && path
                .ancestors()
                .find_map(|existing| canonical(existing).ok())
                .is_some_and(|real| real.starts_with(&self.source))
    }
}

fn plain(text: &str) -> String {
    let text = text.replace('\\', "/");
    let text = text.trim_end_matches('/');
    if cfg!(windows) { text.to_lowercase() } else { text.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_paths_that_climb_out() {
        for path in ["../tool", "a/../../tool", ".."] {
            assert!(leaves(Path::new(path)), "{path}");
        }
        for path in ["./tool", "a/../tool", "tool"] {
            assert!(!leaves(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn a_longer_name_is_another_directory() {
        let guard = Guard { source: PathBuf::from("/x/project"), spellings: vec!["/x/project".to_owned()] };
        for arg in ["/x/project", "/x/project/a", "--out=/x/project/a", "cd '/x/project' && ls"] {
            assert!(guard.is_named_in(arg), "{arg}");
        }
        for arg in ["/x/project2", "/x/project-old/a", "project"] {
            assert!(!guard.is_named_in(arg), "{arg}");
        }
    }
}
