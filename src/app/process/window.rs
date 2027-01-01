//! The windows of an app, on the desktop that the guard made for it.

use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::StationsAndDesktops::SetThreadDesktop;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE, WS_EX_TOOLWINDOW,
};

use super::Window;
use crate::app::guard::platform::Desktop;
use crate::runner::platform::process_path;

/// The class of message boxes and other standard dialogs.
const DIALOG: &str = "#32770";

/// The main windows of these processes, as a user would see them. `close` also asks them to
/// close, like a click on the cross.
pub fn windows(desktop: &Desktop, processes: &[u32], close: bool) -> Vec<Window> {
    // The pointer itself may not go to another thread.
    let desktop = desktop.handle() as usize;
    std::thread::scope(|scope| {
        // A thread sees the windows of one desktop, and only a new one can choose which.
        let found = scope.spawn(move || {
            let mut all: Vec<HWND> = Vec::new();
            // SAFETY: the desktop stays open while the caller holds it; `collect` gets the
            // pointer to `all` only during the call.
            unsafe {
                if SetThreadDesktop(desktop as _) == 0 {
                    return Vec::new();
                }
                EnumWindows(Some(collect), (&raw mut all) as LPARAM);
            }
            all.into_iter().filter_map(|window| look_at(window, processes, close)).collect()
        });
        found.join().unwrap_or_default()
    })
}

unsafe extern "system" fn collect(window: HWND, all: LPARAM) -> i32 {
    // SAFETY: `windows` passes a pointer to its list, which nobody else uses meanwhile.
    unsafe { (*(all as *mut Vec<HWND>)).push(window) };
    1
}

fn look_at(window: HWND, processes: &[u32], close: bool) -> Option<Window> {
    // SAFETY: these calls accept windows that do not exist any more; the buffers are as long
    // as they say.
    unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        let is_main = processes.contains(&owner)
            && IsWindowVisible(window) != 0
            && GetWindow(window, GW_OWNER).is_null()
            && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0;
        if !is_main {
            return None;
        }
        let (mut title, mut class) = ([0u16; 512], [0u16; 64]);
        let title_length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
        let class_length = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        if close {
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
        Some(Window {
            title: String::from_utf16_lossy(&title[..title_length as usize]),
            dialog: String::from_utf16_lossy(&class[..class_length as usize]) == DIALOG,
        })
    }
}

/// Is this program a desktop app that is already running? A second one often only tells the
/// first one to show itself, and that would be the user's own.
pub fn is_open_already(program: &Path) -> bool {
    has_windows(program).unwrap_or(false) && is_running(program).unwrap_or(false)
}

/// Programs say in their file whether they want a console or make windows themselves.
fn has_windows(program: &Path) -> io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    const WINDOWS_GUI: u16 = 2;
    let mut file = std::fs::File::open(program)?;
    let mut start = [0; 0x40];
    file.read_exact(&mut start)?;
    let header = u32::from_le_bytes([start[0x3c], start[0x3d], start[0x3e], start[0x3f]]);
    // Behind the signature and the file header, 68 bytes into the optional header.
    file.seek(SeekFrom::Start(u64::from(header) + 24 + 68))?;
    let mut subsystem = [0; 2];
    file.read_exact(&mut subsystem)?;
    Ok(start.starts_with(b"MZ") && u16::from_le_bytes(subsystem) == WINDOWS_GUI)
}

fn is_running(program: &Path) -> io::Result<bool> {
    let wanted = std::fs::canonicalize(program)?;
    let name = program.file_name().unwrap_or_default();
    // SAFETY: the snapshot is checked and then owned; `entry` has its size set.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        let snapshot = OwnedHandle::from_raw_handle(handle);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            let length = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(0);
            let running = std::ffi::OsString::from_wide(&entry.szExeFile[..length]);
            if running.eq_ignore_ascii_case(name)
                && let Some(path) = process_path(entry.th32ProcessID)
                && std::fs::canonicalize(path).is_ok_and(|path| path == wanted)
            {
                return Ok(true);
            }
            more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_apps_are_told_from_console_programs() {
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(has_windows(&system.join("charmap.exe")).unwrap());
        assert!(!has_windows(&system.join("where.exe")).unwrap());
        assert!(has_windows(&system.join("drivers\\etc\\hosts")).is_err());
        // The test itself runs, but in a console.
        let this = std::env::current_exe().unwrap();
        assert!(is_running(&this).unwrap());
        assert!(!is_open_already(&this));
    }
}
