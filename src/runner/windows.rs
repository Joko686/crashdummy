//! Every command is started suspended, put into its own job object and then resumed.
//! Killing means terminating that job, so nothing else can be hit, and closing the job
//! handle, even through a crash of crashdummy, takes the whole tree down.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

use super::Exit;
use crate::error::{Error, Result};

#[derive(Debug)]
pub struct Tree {
    job: OwnedHandle,
}

pub fn shell(line: &str) -> Command {
    let mut command = Command::new("cmd.exe");
    // `/S` plus one pair of outer quotes hands the line to cmd exactly as written.
    command.raw_arg(format!("/D /S /C \"{line}\""));
    command
}

pub fn prepare(command: &mut Command, _close_stdin: bool) {
    // Without a window the command gets a hidden console of its own, so a prompt cannot
    // take over the user's terminal.
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
}

pub fn start(command: &mut Command) -> io::Result<(Child, Tree)> {
    let job = create_job()?;
    let mut child = command.spawn()?;
    // SAFETY: both handles are open and owned by us.
    let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
    let started = if assigned == 0 { Err(io::Error::last_os_error()) } else { resume(&child) };
    if let Err(error) = started {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, Tree { job }))
}

fn create_job() -> io::Result<OwnedHandle> {
    // SAFETY: null attributes and name are allowed; the result is checked before use.
    let job = unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    // SAFETY: a plain C struct for which all zeroes is valid.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: pointer and size describe `limits`, which outlives the call.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    /// Not in the official headers, but unchanged since Windows XP.
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// Resumes a process that was started suspended. The standard library does not expose
/// the thread handle. Looking the thread up needs a snapshot of all threads of the
/// system, which can take 80 ms: too long to start two instances at the same time, so
/// that is only the fallback.
fn resume(child: &Child) -> io::Result<()> {
    // SAFETY: the process handle is open, owned by `child` and has all access rights.
    if unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0 {
        return Ok(());
    }
    let process = child.id();
    // SAFETY: the snapshot handle is checked and then owned; `entry` has its size set.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(handle);
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let thread = OwnedHandle::from_raw_handle(thread);
                if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            more = Thread32Next(snapshot.as_raw_handle(), &mut entry);
        }
    }
    Err(io::Error::other("the new process has no thread"))
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit::Code(status.code().unwrap_or(-1))
}

impl Tree {
    pub fn has_exited(&mut self, child: &mut Child) -> Result<bool> {
        child
            .try_wait()
            .map(|status| status.is_some())
            .map_err(|e| Error::msg(format!("cannot wait for the command: {e}")))
    }

    pub fn kill(&mut self, _child: &mut Child) {
        // SAFETY: the job handle is open and owned by us.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }

    /// Termination is asynchronous; files stay locked until the last process is gone.
    pub fn wait_until_gone(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.active_processes() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn active_processes(&self) -> u32 {
        // SAFETY: a plain C struct for which all zeroes is valid.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: pointer and size describe `info`, which outlives the call.
        let known = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if known == 0 { 0 } else { info.ActiveProcesses }
    }
}
