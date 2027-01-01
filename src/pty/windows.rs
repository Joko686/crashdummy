//! A pseudo console (ConPTY). The standard library cannot attach one to a new process,
//! so the process is created by hand: suspended, then put into a job like all others.
//!
//! The pseudo console draws the screen itself. What arrives here is its description of
//! the screen, with sequences of its own for the cursor and the title; colours appear
//! only if the command used them, whether through escape sequences or the console API.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, PipeWriter};
use std::mem::size_of;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    WaitForSingleObject,
};

use super::{COLUMNS, ROWS};
use crate::error::{Error, Result};
use crate::runner::platform::Tree;
use crate::runner::{Capture, Exit, Program, RunSpec, Stdin};
use crate::winproc::{Attributes, command_line, environment, wide};

pub struct Session {
    // Fields are dropped in this order: the tree, then the console it is attached to.
    tree: Tree,
    process: OwnedHandle,
    console: Console,
    output: Capture,
}

impl Session {
    pub fn start(spec: &RunSpec) -> Result<Self> {
        let Program::Direct { path, args } = &spec.program else {
            return Err(Error::msg("shell lines cannot run in a terminal"));
        };
        let line = command_line(path, args)?;
        let input = match &spec.stdin {
            Stdin::File(path) => File::open(path).map_err(|e| Error::io("open", path, &e))?,
            Stdin::Null | Stdin::Closed => {
                File::open("NUL").map_err(|e| Error::io("open", Path::new("NUL"), &e))?
            }
        };
        let opened = Console::open().map_err(|e| Error::msg(format!("cannot open a terminal: {e}")))?;
        let (console, screen) = opened;
        let (process, tree) = create(&line, &spec.dir, &environment(&spec.env), &input, &console)
            .map_err(|e| Error::msg(format!("cannot start {}: {e}", path.display())))?;
        Ok(Session { tree, process, console, output: Capture::start(Some(screen), None) })
    }

    pub fn has_exited(&mut self) -> Result<bool> {
        // SAFETY: the process handle is open and owned by us.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(Error::msg(format!("cannot wait for the command: {}", io::Error::last_os_error()))),
        }
    }

    /// Ends whatever is still running and returns how the command ended and what the
    /// screen showed.
    pub fn finish(mut self) -> Result<(Exit, Vec<u8>)> {
        self.settle();
        self.tree.terminate();
        self.tree.wait_until_gone();
        let mut code = 0;
        // SAFETY: the process handle is open, `code` outlives the call.
        if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
            return Err(Error::msg(format!("cannot wait for the command: {}", io::Error::last_os_error())));
        }
        // Only this ends the output; until then the reader waits for more.
        drop(self.console);
        Ok((Exit::Code(code as i32), self.output.take()))
    }

    /// The pseudo console draws with a delay, so the last lines may still be on their way
    /// when the command has already ended.
    fn settle(&self) {
        let quiet = Duration::from_millis(60);
        let deadline = Instant::now() + Duration::from_secs(1);
        let (mut seen, mut since) = (self.output.len(), Instant::now());
        while since.elapsed() < quiet && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            let now = self.output.len();
            if now != seen {
                (seen, since) = (now, Instant::now());
            }
        }
    }
}

struct Console {
    handle: HPCON,
    /// Keyboard input. Never used, but closing it would end the console.
    _keys: PipeWriter,
}

impl Console {
    fn open() -> io::Result<(Self, io::PipeReader)> {
        let (keyboard, keys) = io::pipe()?;
        let (screen, display) = io::pipe()?;
        let size = COORD { X: COLUMNS as i16, Y: ROWS as i16 };
        let mut handle: HPCON = 0;
        // SAFETY: both pipe ends are open; the console duplicates them, so ours may close.
        let result = unsafe {
            CreatePseudoConsole(size, keyboard.as_raw_handle(), display.as_raw_handle(), 0, &mut handle)
        };
        if result < 0 {
            return Err(io::Error::other(format!("error 0x{:08X}", result as u32)));
        }
        Ok((Console { handle, _keys: keys }, screen))
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreatePseudoConsole` and is closed only here.
        unsafe { ClosePseudoConsole(self.handle) };
    }
}

fn create(
    line: &OsStr,
    dir: &Path,
    environment: &[u16],
    input: &File,
    console: &Console,
) -> io::Result<(OwnedHandle, Tree)> {
    let mut line = wide(line);
    let dir = wide(dir.as_os_str());
    let handles = [input.as_raw_handle()];
    let mut attributes = Attributes::new(&handles, Some(console.handle))?;
    // SAFETY: plain C structs for which all zeroes is valid.
    let (mut startup, mut info): (STARTUPINFOEXW, PROCESS_INFORMATION) = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.pointer();
    // Null handles are replaced by the console's, invalid ones are not. Without this flag
    // the process would get crashdummy's own output, if that is redirected.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = handles[0];
    startup.StartupInfo.hStdOutput = null_mut();
    startup.StartupInfo.hStdError = null_mut();
    let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
    // SAFETY: all strings end with a zero, `line` is writable, and everything that is
    // pointed to lives until after the call.
    let created = unsafe {
        CreateProcessW(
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
    let (process, _thread) =
        unsafe { (OwnedHandle::from_raw_handle(info.hProcess), OwnedHandle::from_raw_handle(info.hThread)) };
    match Tree::adopt(process.as_handle(), info.dwProcessId) {
        Ok(tree) => Ok((process, tree)),
        Err(error) => {
            // SAFETY: the handle is open; the process is still suspended and has no children.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            Err(error)
        }
    }
}
