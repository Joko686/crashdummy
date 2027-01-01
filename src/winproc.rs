//! Starting a process by hand on Windows, for what the standard library cannot do: a
//! process on a pseudo console, or one with fewer rights.

use std::ffi::{OsStr, OsString};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::Console::HPCON;
use windows_sys::Win32::System::Threading::{
    DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, UpdateProcThreadAttribute,
};

use crate::error::{Error, Result};
use crate::runner::Env;

/// Extra settings for the creation of a process: the handles that it inherits, which are
/// then the only ones, and a pseudo console.
pub struct Attributes<'a> {
    /// `usize` because the list must be aligned like a pointer.
    buffer: Vec<usize>,
    /// The list keeps a pointer to this.
    _handles: &'a [HANDLE],
}

impl<'a> Attributes<'a> {
    pub fn new(handles: &'a [HANDLE], console: Option<HPCON>) -> io::Result<Self> {
        for &handle in handles {
            // SAFETY: the caller passes open handles.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let count = 1 + u32::from(console.is_some());
        let mut size = 0;
        // SAFETY: the documented way to ask for the size; it fails on purpose.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the buffer has the size that was asked for.
        if unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &mut size) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut list = Attributes { buffer, _handles: handles };
        list.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_ptr().cast(), size_of_val(handles))?;
        if let Some(console) = console {
            // Passed by value, unlike the handles.
            list.set(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, console as *const _, size_of::<HPCON>())?;
        }
        Ok(list)
    }

    pub fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }

    fn set(&mut self, name: u32, value: *const core::ffi::c_void, size: usize) -> io::Result<()> {
        // SAFETY: the list is initialised for as many attributes as `new` sets, and `value`
        // is either a console handle or points to `_handles`, which the list may not outlive.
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

/// With the zero at the end that Windows expects.
pub fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Our environment with the changes of the spec, as sorted `NAME=value` strings.
pub fn environment(env: &Env) -> Vec<u16> {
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
pub fn command_line(path: &Path, args: &[OsString]) -> Result<OsString> {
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
