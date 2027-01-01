//! Temporary copies of the working directory.
//!
//! The original directory is read exactly once, into a pristine seed. Every run then
//! gets its own copy of that seed, so nothing the tested command does in its working
//! directory reaches the original, and later runs never see what earlier ones left.

use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::glob;
use crate::options::Options;
use crate::stale;

/// Limits for the copied directory, so `crashdummy` in `$HOME` stops early.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub bytes: u64,
    pub entries: usize,
}

/// Owns the temporary root. Dropping it deletes everything, unless `keep` is set.
#[derive(Debug)]
pub struct Workspace {
    source: PathBuf,
    root: PathBuf,
    leaf: OsString,
    next: Cell<usize>,
    keep: bool,
    /// Missing with `keep`: the next test would otherwise delete the directory.
    lock: Option<File>,
    /// Things worth telling the user about the copy, e.g. links that led outside.
    pub notes: Vec<String>,
}

/// One copy of the working directory plus a private temp directory.
#[derive(Debug, Clone)]
pub struct Sandbox {
    /// Holds `work` and `tmp`; unique per sandbox, same length for all of them.
    pub outer: PathBuf,
    /// The working directory for the command.
    pub work: PathBuf,
    /// What `TMPDIR`, `TEMP` and `TMP` point to.
    pub tmp: PathBuf,
}

impl Workspace {
    pub fn create(source: &Path, options: &Options) -> Result<Self> {
        let source = canonical(source)?;
        if !source.is_dir() {
            return Err(Error::msg(format!("{} is not a directory", source.display())));
        }
        let base = canonical(&std::env::temp_dir())?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() & 0xFFFF_FFFF);
        let root = base.join(format!("crashdummy-{}-{stamp:08x}", std::process::id()));
        stale::sweep(&base);
        create_private(&root).map_err(|e| Error::io("create", &root, &e))?;
        let lock = if options.keep {
            None
        } else {
            Some(stale::hold(&root).map_err(|e| Error::io("write to", &root, &e))?)
        };

        let leaf = source.file_name().map_or_else(|| OsString::from("work"), OsStr::to_owned);
        let mut workspace = Workspace {
            source: source.clone(),
            root,
            leaf,
            next: Cell::new(0),
            keep: options.keep,
            lock,
            notes: Vec::new(),
        };
        let seed = workspace.seed();
        let mut copier = Copier {
            source: source.clone(),
            seed: seed.clone(),
            skip: workspace.root.clone(),
            exclude: &options.exclude,
            limits: options.limits,
            allow_outside: options.allow_outside,
            bytes: 0,
            entries: 0,
            ancestors: vec![source.clone()],
            notes: Vec::new(),
        };
        fs::create_dir(&seed).map_err(|e| Error::io("create", &seed, &e))?;
        copier.directory(&source, &seed, "")?;
        workspace.notes = copier.notes;
        Ok(workspace)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The original directory, which is only read.
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Its name, which every copy keeps.
    pub fn leaf(&self) -> &Path {
        Path::new(&self.leaf)
    }

    /// The untouched copy that all sandboxes are made from.
    pub fn seed(&self) -> PathBuf {
        self.root.join("seed")
    }

    /// A fresh copy. The directory keeps its original name, since some tools use it.
    pub fn sandbox(&self) -> Result<Sandbox> {
        self.sandbox_at(Path::new(&self.leaf))
    }

    /// A fresh copy whose working directory is `<sandbox>/<relative>`, for path tests.
    pub fn sandbox_at(&self, relative: &Path) -> Result<Sandbox> {
        let number = self.next.get();
        self.next.set(number + 1);
        let outer = self.root.join(format!("t{number:04}"));
        let sandbox = Sandbox { work: outer.join("w").join(relative), tmp: outer.join("tmp"), outer };
        for dir in [&sandbox.work, &sandbox.tmp] {
            fs::create_dir_all(dir).map_err(|e| Error::io("create", dir, &e))?;
        }
        copy_plain(&self.seed(), &sandbox.work)?;
        Ok(sandbox)
    }

    /// Deletes a sandbox early to save disk space. Does nothing with `--keep`.
    pub fn discard(&self, sandbox: &Sandbox) {
        if !self.keep {
            remove_tree(&sandbox.outer);
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        drop(self.lock.take());
        if !self.keep {
            remove_tree(&self.root);
        }
    }
}

/// `fs::canonicalize` without the `\\?\` prefix that many Windows programs reject.
/// Resolving matters: macOS temp paths go through a link, Windows ones may use 8.3 names.
pub fn canonical(path: &Path) -> Result<PathBuf> {
    let full = fs::canonicalize(path).map_err(|e| Error::io("open", path, &e))?;
    #[cfg(windows)]
    if let Some(text) = full.to_str()
        && let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return Ok(PathBuf::from(rest));
    }
    Ok(full)
}

struct Copier<'a> {
    source: PathBuf,
    seed: PathBuf,
    skip: PathBuf,
    exclude: &'a [String],
    limits: Limits,
    allow_outside: bool,
    bytes: u64,
    entries: usize,
    /// Real paths of the directories being copied, to stop at link cycles.
    ancestors: Vec<PathBuf>,
    notes: Vec<String>,
}

impl Copier<'_> {
    fn directory(&mut self, from: &Path, to: &Path, relative: &str) -> Result<()> {
        let entries = fs::read_dir(from).map_err(|e| Error::io("read", from, &e))?;
        for entry in entries {
            if crate::interrupt::requested() {
                return Err(Error::Interrupted);
            }
            let entry = entry.map_err(|e| Error::io("read", from, &e))?;
            let name = entry.file_name();
            let path = entry.path();
            let inside = join(relative, &name.to_string_lossy());
            if path == self.skip || self.exclude.iter().any(|p| glob::covers(p, &inside)) {
                continue;
            }
            self.entries += 1;
            self.check_limits()?;
            let target = to.join(&name);
            let kind = entry.file_type().map_err(|e| Error::io("read", &path, &e))?;
            if kind.is_dir() {
                self.subdirectory(&path, &target, &inside)?;
            } else if kind.is_file() {
                if name == ".git" && !self.allow_outside && leads_to_repository(&path) {
                    self.notes.push(format!(
                        "{inside} leads to a repository outside the directory and was not copied, so the \
                         command sees no git repository; --allow-outside copies it"
                    ));
                    continue;
                }
                self.file(&path, &target)?;
            } else if kind.is_symlink() {
                self.link(&path, &target, &inside)?;
            } else {
                self.notes.push(format!("{inside} is not a regular file and was not copied"));
            }
        }
        Ok(())
    }

    fn subdirectory(&mut self, from: &Path, to: &Path, relative: &str) -> Result<()> {
        fs::create_dir(to).map_err(|e| Error::io("create", to, &e))?;
        let real = canonical(from)?;
        if self.ancestors.contains(&real) {
            self.notes.push(format!("{relative} links back to a parent directory and was left empty"));
            return Ok(());
        }
        self.ancestors.push(real);
        let result = self.directory(from, to, relative);
        self.ancestors.pop();
        result
    }

    fn file(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.bytes += fs::metadata(from).map_err(|e| Error::io("read", from, &e))?.len();
        self.check_limits()?;
        fs::copy(from, to).map_err(|e| Error::io("copy", from, &e))?;
        Ok(())
    }

    /// Links inside the directory stay links, pointing into the copy. Links that lead
    /// outside are replaced by what they point to, so writes cannot escape through them.
    fn link(&mut self, from: &Path, to: &Path, relative: &str) -> Result<()> {
        let Ok(real) = canonical(from) else {
            self.notes.push(format!("{relative} is a dangling link and was not copied"));
            return Ok(());
        };
        if let Ok(inside) = real.strip_prefix(&self.source) {
            let depth = relative.matches('/').count();
            let mut target: PathBuf = std::iter::repeat_n("..", depth).collect();
            target.push(inside);
            if target.as_os_str().is_empty() {
                target.push(".");
            }
            debug_assert!(to.starts_with(&self.seed));
            if make_link(&target, to, real.is_dir()).is_ok() {
                return Ok(());
            }
        } else {
            self.notes
                .push(format!("{relative} links outside the directory; its content was copied instead"));
        }
        if real.is_dir() { self.subdirectory(from, to, relative) } else { self.file(from, to) }
    }

    fn check_limits(&self) -> Result<()> {
        if self.bytes > self.limits.bytes || self.entries > self.limits.entries {
            return Err(Error::msg(format!(
                "{} is too large to copy for every run (limit: {} MB, {} files)\n\
                 leave out what the command does not need, e.g. --exclude target --exclude node_modules,\n\
                 or run crashdummy in a smaller directory; --max-copy-mb raises the size limit",
                self.source.display(),
                self.limits.bytes / 1_000_000,
                self.limits.entries
            )));
        }
        Ok(())
    }
}

/// Copies a directory outside the tested one under the same rules, to the empty directory
/// `to`. Returns what is worth telling the user.
pub(crate) fn copy_directory(source: &Path, to: &Path, options: &Options) -> Result<Vec<String>> {
    let mut copier = Copier {
        source: source.to_owned(),
        seed: to.to_owned(),
        skip: to.to_owned(),
        exclude: &options.exclude,
        limits: options.limits,
        allow_outside: options.allow_outside,
        bytes: 0,
        entries: 0,
        ancestors: vec![source.to_owned()],
        notes: Vec::new(),
    };
    copier.directory(source, to, "")?;
    Ok(copier.notes)
}

/// In linked worktrees, `.git` is a file with the path of the real repository. A copy of
/// it would let the command change the index and leave locks there.
fn leads_to_repository(file: &Path) -> bool {
    fs::read_to_string(file).is_ok_and(|text| {
        text.strip_prefix("gitdir:").is_some_and(|path| Path::new(path.trim()).is_absolute())
    })
}

/// Other users must not read copies of files that a private directory protected.
fn create_private(dir: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") }
}

#[cfg(unix)]
fn make_link(target: &Path, at: &Path, _dir: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn make_link(target: &Path, at: &Path, dir: bool) -> io::Result<()> {
    // Needs developer mode or admin rights; the caller falls back to copying.
    if dir {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    }
}

/// Copies the seed, which holds only directories, files and relative inner links.
pub(crate) fn copy_plain(from: &Path, to: &Path) -> Result<()> {
    for entry in fs::read_dir(from).map_err(|e| Error::io("read", from, &e))? {
        if crate::interrupt::requested() {
            return Err(Error::Interrupted);
        }
        let entry = entry.map_err(|e| Error::io("read", from, &e))?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| Error::io("read", &path, &e))?;
        if kind.is_dir() {
            fs::create_dir(&target).map_err(|e| Error::io("create", &target, &e))?;
            copy_plain(&path, &target)?;
        } else if kind.is_symlink() {
            let link = fs::read_link(&path).map_err(|e| Error::io("read", &path, &e))?;
            make_link(&link, &target, path.is_dir()).map_err(|e| Error::io("link", &target, &e))?;
        } else {
            fs::copy(&path, &target).map_err(|e| Error::io("copy", &path, &e))?;
        }
    }
    Ok(())
}

/// Best effort with retries: on Windows, scanners and dying processes hold files briefly.
pub(crate) fn remove_tree(path: &Path) {
    for attempt in 0..6 {
        match fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(_) => {
                make_writable(path);
                std::thread::sleep(Duration::from_millis(20 << attempt));
            }
        }
    }
}

/// Clears read-only flags that would stop the deletion. Never follows links.
fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_symlink() {
        return;
    }
    let mut permissions = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.is_dir() && permissions.mode() & 0o700 != 0o700 {
            permissions.set_mode(permissions.mode() | 0o700);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(windows)]
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)] // Windows only: clears one attribute.
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            make_writable(&entry.path());
        }
    }
}
