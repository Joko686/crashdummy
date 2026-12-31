//! Writes report files: checked before the long run, replaced in one step at the end.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// A file that will be written later.
#[derive(Debug)]
pub struct Target {
    path: PathBuf,
}

impl Target {
    /// Fails now if the file could not be written later.
    pub fn new(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path).map_err(|e| Error::io("write", path, &e))?;
        if path.is_dir() {
            return Err(Error::msg(format!("cannot write {}: it is a directory", path.display())));
        }
        let target = Target { path };
        let probe = target.temporary();
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .map_err(|e| Error::io("write", &target.path, &e))?;
        let _ = fs::remove_file(&probe);
        Ok(target)
    }

    /// Through a temporary file and a rename: a kill leaves the old file or the new one.
    pub fn write(&self, content: &str) -> Result<()> {
        let temporary = self.temporary();
        let written = fs::File::create(&temporary)
            .and_then(|mut file| file.write_all(content.as_bytes()).and_then(|()| file.sync_all()))
            .and_then(|()| fs::rename(&temporary, &self.path));
        written.map_err(|e| {
            let _ = fs::remove_file(&temporary);
            Error::io("write", &self.path, &e)
        })
    }

    fn temporary(&self) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.tmp", std::process::id()));
        self.path.with_file_name(name)
    }
}
