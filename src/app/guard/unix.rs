//! Trying the protection out with a shell, because it only ever applies to a process that
//! gives up its rights for good.

use std::path::Path;
use std::process::{Command, Stdio};

use super::platform::Inner;

/// Creates a file in `dir` from within the protection. `Err` if the shell did not run.
pub fn can_write(inner: &Inner, dir: &Path) -> Result<bool, String> {
    let file = dir.join(format!(".crashdummy-probe-{}", std::process::id()));
    let mut command = Command::new("/bin/sh");
    // The echo tells a shell that ran and failed to write from one that never ran.
    command.args(["-c", r#"echo ran; : > "$1""#, "sh"]).arg(&file);
    let mut command = inner.protect(command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("the protection cannot be switched on ({error})"))?;
    if !output.stdout.starts_with(b"ran") {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.lines().next().unwrap_or("no message");
        return Err(format!("the protection cannot be switched on ({said})"));
    }
    let written = file.exists();
    if written {
        let _ = std::fs::remove_file(&file);
    }
    Ok(written)
}
