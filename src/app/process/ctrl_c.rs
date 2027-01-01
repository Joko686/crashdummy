//! Presses Ctrl-C in the console of an app.
//!
//! Only a program inside a console can do that, and crashdummy has to stay in the user's. So
//! it starts itself once more as a helper, which joins the console of the app.

use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};

use windows_sys::Win32::System::Console::{
    AttachConsole, CTRL_C_EVENT, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

/// Tells the helper what it is, with the ids of the processes to try.
const VARIABLE: &str = "CRASHDUMMY_PRESS_CTRL_C";

/// `false` if none of these processes has a console.
pub fn press(processes: &[u32]) -> io::Result<bool> {
    let ids: Vec<String> = processes.iter().map(u32::to_string).collect();
    let status = Command::new(std::env::current_exe()?)
        .env(VARIABLE, ids.join(","))
        .creation_flags(DETACHED_PROCESS)
        .status()?;
    Ok(status.success())
}

/// A program that was started in the background may have been told to ignore Ctrl-C, and what
/// it starts would inherit that.
pub fn listen() {
    // SAFETY: a plain system call without pointers.
    unsafe { SetConsoleCtrlHandler(None, 0) };
}

/// To be called at the very start of crashdummy. `Some` if this process is the helper and
/// has done its work.
pub fn as_helper() -> Option<ExitCode> {
    let ids = std::env::var(VARIABLE).ok()?;
    let pressed = ids.split(',').filter_map(|id| id.parse().ok()).any(|id: u32| {
        // SAFETY: plain system calls without pointers. Ctrl-C also reaches this process,
        // which therefore ignores it.
        unsafe {
            AttachConsole(id) != 0
                && SetConsoleCtrlHandler(None, 1) != 0
                && GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) != 0
        }
    });
    Some(if pressed { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
