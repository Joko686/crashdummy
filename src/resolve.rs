//! Finds the program to run.

use std::path::{Path, PathBuf};

/// Resolves `program` the way a shell in `dir` would, so that `./tool` means the copy.
pub fn resolve_program(program: &str, dir: &Path) -> Option<PathBuf> {
    let as_path = Path::new(program);
    if as_path.is_absolute() {
        return executable(as_path);
    }
    if as_path.components().count() > 1 || program.starts_with('.') {
        return executable(&dir.join(as_path));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|entry| !entry.as_os_str().is_empty())
        .find_map(|entry| executable(&entry.join(program)))
}

#[cfg(unix)]
fn executable(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then(|| path.to_owned())
}

/// Tries the name as given and with each `PATHEXT` extension, so `npm` finds `npm.cmd`.
#[cfg(windows)]
fn executable(path: &Path) -> Option<PathBuf> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let has_known_extension = path.extension().is_some_and(|own| {
        extensions.split(';').any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&own.to_string_lossy()))
    });
    if has_known_extension && path.is_file() {
        return Some(path.to_owned());
    }
    extensions.split(';').filter(|e| !e.is_empty()).find_map(|extension| {
        let mut name = path.as_os_str().to_owned();
        name.push(extension.to_lowercase());
        let candidate = PathBuf::from(name);
        candidate.is_file().then_some(candidate)
    })
}
