//! `sandbox-exec` with a profile that forbids all writes outside some directories. Apple
//! calls the tool deprecated, but it is part of every macOS and the system uses the same
//! mechanism for itself.

use std::fs;
use std::path::Path;
use std::process::Command;

pub use super::unix::can_write;
use crate::sandbox::canonical;

const TOOL: &str = "/usr/bin/sandbox-exec";

#[derive(Debug)]
pub struct Inner {
    profile: String,
}

impl Inner {
    pub fn new(allowed: &Path) -> Result<Self, String> {
        fs::create_dir(allowed).map_err(|e| format!("cannot create {}: {e}", allowed.display()))?;
        if !Path::new(TOOL).exists() {
            return Err(format!("{TOOL} is missing"));
        }
        // The profile is compared with real paths, and `/var` is a link.
        let allowed = canonical(allowed).map_err(|error| error.to_string())?;
        let allowed = allowed.to_str().ok_or("its path is not valid text")?;
        let allowed = allowed.replace('\\', r"\\").replace('"', "\\\"");
        // Settings normally go through a service, which runs outside of the protection. Without
        // it, the app writes its settings file itself.
        let profile = format!(
            "(version 1)\n\
             (allow default)\n\
             (deny file-write*)\n\
             (allow file-write* (subpath \"{allowed}\") (literal \"/dev/null\") (literal \"/dev/zero\")\n\
             (literal \"/dev/dtracehelper\") (regex #\"^/dev/(tty|ptmx|pty)\"))\n\
             (deny mach-lookup (global-name \"com.apple.cfprefsd.agent\")\n\
             (global-name \"com.apple.cfprefsd.daemon\"))\n"
        );
        Ok(Inner { profile })
    }

    /// There is no gap that would have to be watched.
    pub fn check(&self) -> Result<(), String> {
        Ok(())
    }

    /// The same command, started through the tool, which then becomes the command.
    pub fn protect(&self, command: Command) -> Command {
        let mut outer = Command::new(TOOL);
        outer.arg("-p").arg(&self.profile).arg(command.get_program()).args(command.get_args());
        if let Some(dir) = command.get_current_dir() {
            outer.current_dir(dir);
        }
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => outer.env(name, value),
                None => outer.env_remove(name),
            };
        }
        outer
    }
}
