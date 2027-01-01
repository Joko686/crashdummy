//! The app gets the token and the desktop of the guard, and a job object of its own, which
//! no process can leave.

use std::io::{self, PipeReader};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::rc::Rc;

use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, WaitForSingleObject,
};

use super::{Asked, Launch, Window, ctrl_c, window};
use crate::app::guard::Guard;
use crate::app::guard::platform::Desktop;
use crate::runner::Exit;
use crate::runner::platform::Tree;
use crate::winproc::{Attributes, command_line, environment, wide};

#[derive(Debug)]
pub struct Process {
    handle: OwnedHandle,
    tree: Tree,
    desktop: Rc<Desktop>,
}

pub fn start(launch: &Launch, guard: &Guard) -> io::Result<(Process, PipeReader, PipeReader)> {
    ctrl_c::listen();
    let mut line = wide(&command_line(&launch.path, &launch.args).map_err(io::Error::other)?);
    let environment = environment(&launch.env);
    let dir = wide(launch.dir.as_os_str());
    let mut desktop = wide(guard.inner.desktop().path().as_ref());
    let input = std::fs::File::open("NUL")?;
    let (stdout, out) = io::pipe()?;
    let (stderr, err) = io::pipe()?;
    let handles = [input.as_raw_handle(), out.as_raw_handle(), err.as_raw_handle()];
    let mut attributes = Attributes::new(&handles, None)?;
    // SAFETY: plain C structs for which all zeroes is valid.
    let (mut startup, mut info): (STARTUPINFOEXW, PROCESS_INFORMATION) = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.pointer();
    startup.StartupInfo.lpDesktop = desktop.as_mut_ptr();
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [startup.StartupInfo.hStdInput, startup.StartupInfo.hStdOutput, startup.StartupInfo.hStdError] = handles;
    let flags =
        CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
    // SAFETY: all strings end with a zero, `line` and `desktop` are writable, and everything
    // that is pointed to lives until after the call.
    let created = unsafe {
        CreateProcessAsUserW(
            guard.inner.token(),
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            flags,
            environment.as_ptr().cast(),
            dir.as_ptr(),
            (&raw const startup).cast(),
            &mut info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so both handles are open and belong to us alone.
    let (handle, _thread) =
        unsafe { (OwnedHandle::from_raw_handle(info.hProcess), OwnedHandle::from_raw_handle(info.hThread)) };
    match Tree::adopt(handle.as_handle(), info.dwProcessId) {
        Ok(tree) => Ok((Process { handle, tree, desktop: guard.inner.desktop() }, stdout, stderr)),
        Err(error) => {
            // SAFETY: the handle is open; the process is still suspended and has no children.
            unsafe { TerminateProcess(handle.as_raw_handle(), 1) };
            Err(error)
        }
    }
}

impl Process {
    pub fn exit(&mut self) -> io::Result<Option<Exit>> {
        let mut code = 0;
        // SAFETY: the process handle is open, `code` outlives the call.
        unsafe {
            match WaitForSingleObject(self.handle.as_raw_handle(), 0) {
                WAIT_TIMEOUT => return Ok(None),
                WAIT_OBJECT_0 if GetExitCodeProcess(self.handle.as_raw_handle(), &mut code) != 0 => {}
                _ => return Err(io::Error::last_os_error()),
            }
        }
        Ok(Some(Exit::Code(code as i32)))
    }

    fn ids(&self) -> Vec<u32> {
        self.tree.processes().into_iter().map(|(id, _)| id).collect()
    }

    pub fn windows(&self) -> Vec<Window> {
        window::windows(&self.desktop, &self.ids(), false)
    }

    pub fn ask_to_stop(&self) -> io::Result<Asked> {
        // Nobody else may get one of these ids before the request has arrived.
        let held = self.tree.hold();
        let ids: Vec<u32> = held.iter().map(|&(id, _)| id).collect();
        if !window::windows(&self.desktop, &ids, true).is_empty() {
            return Ok(Asked::Window);
        }
        Ok(if ctrl_c::press(&ids)? { Asked::CtrlC } else { Asked::Impossible })
    }

    pub fn running(&self) -> Vec<String> {
        self.tree
            .processes()
            .into_iter()
            .map(|(_, name)| name)
            .filter(|name| !name.eq_ignore_ascii_case("conhost.exe"))
            .collect()
    }

    pub fn kill(&mut self) {
        self.tree.terminate();
        self.tree.wait_until_gone();
    }
}
