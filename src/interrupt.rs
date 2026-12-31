//! Ctrl-C handling: the handler only sets a flag. The runner polls it, kills the
//! process tree it is watching and returns [`Error::Interrupted`](crate::Error), so
//! temporary directories are removed on the normal way out.

use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub fn requested() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

#[cfg(unix)]
pub fn install() {
    extern "C" fn on_signal(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
        // The terminal was closed. Under `nohup` this is ignored and has to stay so.
        if libc::signal(libc::SIGHUP, handler) == libc::SIG_IGN {
            libc::signal(libc::SIGHUP, libc::SIG_IGN);
        }
    }
}

#[cfg(windows)]
pub fn install() {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};

    unsafe extern "system" fn on_event(event: u32) -> i32 {
        INTERRUPTED.store(true, Ordering::Relaxed);
        // The window is closed or the user logs off. Windows ends the process as soon as
        // this returns, so leave the main thread the time to clean up.
        if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        1
    }
    // SAFETY: the handler is a plain function that lives for the whole process.
    unsafe {
        SetConsoleCtrlHandler(Some(on_event), 1);
    }
}
