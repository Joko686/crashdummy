//! A pseudo console (ConPTY). The standard library cannot attach one to a new process,
//! so the process is created by hand: suspended, then put into a job like all others.
//!
//! The pseudo console draws the screen itself. What arrives here is its description of
//! the screen, with sequences of its own for the cursor and the title; colours appear
//! only if the command used them, whether through escape sequences or the console API.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, PipeWriter};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

use super::{COLUMNS, ROWS};
use crate::error::{Error, Result};
use crate::runner::platform::Tree;
use crate::runner::{Capture, Env, Exit, Program, RunSpec, Stdin};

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

/// The two extra settings for `CreateProcessW`: the console, and the only handle that the
/// new process inherits.
struct Attributes<'a> {
    /// `usize` because the list must be aligned like a pointer.
    buffer: Vec<usize>,
    /// The list keeps a pointer to this.
    _handles: &'a [HANDLE; 1],
}

impl<'a> Attributes<'a> {
    fn new(console: &Console, handles: &'a [HANDLE; 1]) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: the documented way to ask for the size; it fails on purpose.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the buffer has the size that was asked for.
        if unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), 2, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut list = Attributes { buffer, _handles: handles };
        // The console is passed by value, the handles by address.
        list.set(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, console.handle as *const _, size_of::<HPCON>())?;
        list.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_ptr().cast(), size_of::<[HANDLE; 1]>())?;
        Ok(list)
    }

    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }

    fn set(&mut self, name: u32, value: *const core::ffi::c_void, size: usize) -> io::Result<()> {
        // SAFETY: the list is initialised for two attributes, and `value` is either a
        // console handle or points to `_handles`, which the list may not outlive.
        let set = unsafe {
            UpdateProcThreadAttribute(self.pointer(), 0, name as usize, value, size, null_mut(), null())
        };
        if set == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: the list was initialised in `new`.
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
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
    // SAFETY: the handle is open.
    if unsafe { SetHandleInformation(handles[0], HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = Attributes::new(console, &handles)?;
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

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Our environment with the changes of the spec, as sorted `NAME=value` strings.
fn environment(env: &Env) -> Vec<u16> {
    let same =
        |a: &OsStr, b: &OsStr| a.to_string_lossy().to_uppercase() == b.to_string_lossy().to_uppercase();
    let mut all: Vec<(OsString, OsString)> =
        if env.clear { Vec::new() } else { std::env::vars_os().collect() };
    all.retain(|(name, _)| {
        !env.remove.iter().any(|r| same(r, name)) && !env.set.iter().any(|(s, _)| same(s, name))
    });
    all.extend(env.set.iter().cloned());
    all.sort_by_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in &all {
        block.extend(name.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
    }
    // An empty block needs two zeroes as well.
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Program and arguments in one string, split again by the C runtime of the program.
fn command_line(path: &Path, args: &[OsString]) -> Result<OsString> {
    let batch =
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut line = OsString::new();
    if batch {
        // `cmd` expands these even between quotes, and there is no reliable way around it.
        let special = |arg: &OsString| arg.to_string_lossy().contains(['"', '%', '\r', '\n']);
        if args.iter().chain([&path.as_os_str().to_owned()]).any(special) {
            return Err(Error::msg("a batch file with quotes or percent signs in its arguments"));
        }
        line.push("cmd.exe /E:ON /V:OFF /D /S /C \"");
    }
    line.push("\"");
    line.push(path);
    line.push("\"");
    for arg in args {
        line.push(" ");
        line.push(quoted(arg));
    }
    if batch {
        line.push("\"");
    }
    Ok(line)
}

/// The rules of `CommandLineToArgvW`: backslashes are special only before a quote.
fn quoted(arg: &OsStr) -> OsString {
    use std::os::windows::ffi::OsStringExt;
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    let mut out = vec![QUOTE];
    let mut backslashes = 0;
    for unit in arg.encode_wide() {
        if unit == QUOTE {
            out.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
        }
        backslashes = if unit == BACKSLASH { backslashes + 1 } else { 0 };
        out.push(unit);
    }
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    out.push(QUOTE);
    OsString::from_wide(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_like_the_c_runtime_expects() {
        for (arg, expected) in [
            ("plain", r#""plain""#),
            ("", r#""""#),
            (r"a b\", r#""a b\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"\" x"#, r#""\\\" x""#),
            (r"c:\dir\file", r#""c:\dir\file""#),
        ] {
            assert_eq!(quoted(OsStr::new(arg)), expected, "{arg}");
        }
    }

    #[test]
    fn batch_files_go_through_cmd_or_are_refused() {
        let line = command_line(Path::new(r"C:\x y\npm.cmd"), &["run".into(), "a&b".into()]).unwrap();
        assert_eq!(line, r#"cmd.exe /E:ON /V:OFF /D /S /C ""C:\x y\npm.cmd" "run" "a&b"""#);
        assert!(command_line(Path::new("npm.cmd"), &["%PATH%".into()]).is_err());
    }

    #[test]
    fn the_environment_block_follows_the_spec() {
        let mut env = Env { clear: true, ..Env::default() };
        assert_eq!(environment(&env), [0, 0]);
        env.set("b", "2");
        env.set("A", "1");
        assert_eq!(String::from_utf16(&environment(&env)).unwrap(), "A=1\0b=2\0\0");
        env.clear = false;
        env.remove("path");
        let block = String::from_utf16(&environment(&env)).unwrap().to_uppercase();
        assert!(!block.split('\0').any(|line| line.starts_with("PATH=")));
        assert!(block.contains("SYSTEMROOT="));
    }
}
