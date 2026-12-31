//! Prints a red word, depending on the first argument: `always`, `polite` (on a terminal
//! and without `NO_COLOR`), `stubborn` (on a terminal, whatever `NO_COLOR` says) or
//! `never`. It also says whether stdin and stdout are terminals.

use std::io::{IsTerminal, Write};

fn main() {
    enable_escape_sequences();
    let terminal = std::io::stdout().is_terminal();
    let wanted = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
    let red = match std::env::args().nth(1).as_deref() {
        Some("always") => true,
        Some("polite") => terminal && wanted,
        Some("stubborn") => terminal,
        _ => false,
    };
    let word = if red { "\x1b[31mred\x1b[0m" } else { "red" };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{word} stdin:{} stdout:{terminal}", std::io::stdin().is_terminal());
}

/// Older consoles show escape sequences as text until a program asks for them.
#[cfg(windows)]
fn enable_escape_sequences() {
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
        fn GetConsoleMode(handle: *mut core::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut core::ffi::c_void, mode: u32) -> i32;
    }
    let mut mode = 0;
    // SAFETY: plain system calls; they fail without effect if stdout is not a console.
    unsafe {
        let handle = GetStdHandle(-11i32 as u32);
        if GetConsoleMode(handle, &mut mode) != 0 {
            SetConsoleMode(handle, mode | 4);
        }
    }
}

#[cfg(not(windows))]
fn enable_escape_sequences() {}
