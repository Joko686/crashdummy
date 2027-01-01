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

/// Stops the test when the program that started crashdummy ends, as if it had pressed
/// Ctrl-C. For front ends: after a crash or a forced end of theirs, nobody else would.
#[cfg(unix)]
pub fn watch_parent() {
    // SAFETY: a plain system call that cannot fail.
    let parent = || unsafe { libc::getppid() };
    let first = parent();
    std::thread::spawn(move || {
        // An orphan gets a new parent.
        while parent() == first {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        INTERRUPTED.store(true, Ordering::Relaxed);
    });
}

#[cfg(windows)]
pub fn watch_parent() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

    if let Some(parent) = parent::open() {
        std::thread::spawn(move || {
            // SAFETY: the handle is open and owned by this thread.
            unsafe { WaitForSingleObject(parent.as_raw_handle(), INFINITE) };
            INTERRUPTED.store(true, Ordering::Relaxed);
        });
    }
}

#[cfg(windows)]
mod parent {
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE,
    };

    /// The process that started this one, if it still exists.
    pub fn open() -> Option<OwnedHandle> {
        let id = id()?;
        // SAFETY: the result is checked and then owned.
        let parent = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, id);
            if handle.is_null() {
                return None;
            }
            OwnedHandle::from_raw_handle(handle)
        };
        // Windows gives the id of an ended process to a new one. A parent is older.
        // SAFETY: this pseudo handle is always valid.
        let own = started(unsafe { GetCurrentProcess() })?;
        (started(parent.as_raw_handle())? <= own).then_some(parent)
    }

    fn id() -> Option<u32> {
        let own = std::process::id();
        // SAFETY: the snapshot handle is checked and then owned; `entry` has its size set.
        unsafe {
            let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let snapshot = OwnedHandle::from_raw_handle(handle);
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
            while more != 0 {
                if entry.th32ProcessID == own {
                    return Some(entry.th32ParentProcessID);
                }
                more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
            }
        }
        None
    }

    fn started(process: HANDLE) -> Option<u64> {
        let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open and all pointers are valid for the call.
        let known = unsafe { GetProcessTimes(process, created, exited, kernel, user) };
        (known != 0).then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }
}
