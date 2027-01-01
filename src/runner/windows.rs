//! Every command is started suspended, put into its own job object and then resumed.
//! Killing means terminating that job, so nothing else can be hit, and closing the job
//! handle, even through a crash of crashdummy, takes the whole tree down.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, ResumeThread, THREAD_SUSPEND_RESUME,
    WaitForSingleObject,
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
    let mut child = command.spawn()?;
    match Tree::adopt(child.as_handle(), child.id()) {
        Ok(tree) => Ok((child, tree)),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(error)
        }
    }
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
fn resume(handle: BorrowedHandle, process: u32) -> io::Result<()> {
    // SAFETY: the process handle is open and, as we created the process, has all access rights.
    if unsafe { NtResumeProcess(handle.as_raw_handle()) } >= 0 {
        return Ok(());
    }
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

/// The program of a running process. Empty if the system does not tell, `None` if it has ended.
pub(crate) fn process_path(id: u32) -> Option<String> {
    // SAFETY: the handle is checked and then owned; the buffer is as long as it says.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, id);
        if handle.is_null() {
            // Ended in the meantime, or protected, which still means that it is there.
            let gone = io::Error::last_os_error().raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32);
            return (!gone).then(String::new);
        }
        let process = OwnedHandle::from_raw_handle(handle);
        if WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_OBJECT_0 {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        if QueryFullProcessImageNameW(process.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut length) == 0 {
            length = 0;
        }
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

/// The file name of a running process, or `None` if it has ended.
fn name(id: u32) -> Option<String> {
    let path = process_path(id)?;
    let name = path.rsplit('\\').next().filter(|name| !name.is_empty());
    Some(name.map_or_else(|| format!("process {id}"), str::to_owned))
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit::Code(status.code().unwrap_or(-1))
}

impl Tree {
    /// Puts a process that was created suspended into a job of its own and lets it run.
    pub fn adopt(process: BorrowedHandle, id: u32) -> io::Result<Tree> {
        let job = create_job()?;
        // SAFETY: both handles are open.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        resume(process, id)?;
        Ok(Tree { job })
    }

    pub fn has_exited(&mut self, child: &mut Child) -> Result<bool> {
        child
            .try_wait()
            .map(|status| status.is_some())
            .map_err(|e| Error::msg(format!("cannot wait for the command: {e}")))
    }

    pub fn kill(&mut self, _child: &mut Child) {
        self.terminate();
    }

    pub fn terminate(&mut self) {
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

    /// The processes in the job with open handles. As long as a handle is open, Windows gives
    /// the id to no other process.
    pub fn hold(&self) -> Vec<(u32, OwnedHandle)> {
        let open = |id| {
            let mut inside = 0;
            // SAFETY: the handle is checked and then owned; `inside` outlives the call.
            unsafe {
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, id);
                if handle.is_null() {
                    return None;
                }
                let process = OwnedHandle::from_raw_handle(handle);
                let known = IsProcessInJob(process.as_raw_handle(), self.job.as_raw_handle(), &mut inside);
                (known != 0 && inside != 0).then_some((id, process))
            }
        };
        self.processes().into_iter().filter_map(|(id, _)| open(id)).collect()
    }

    /// Id and name of every process in the job that has not ended.
    pub fn processes(&self) -> Vec<(u32, String)> {
        let mut room = 64;
        loop {
            // Two counters, then the ids; all as wide as a pointer after the counters.
            let mut buffer = vec![0usize; 1 + room];
            // SAFETY: pointer and size describe `buffer`, which outlives the call.
            let known = unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    size_of_val(&buffer[..]) as u32,
                    std::ptr::null_mut(),
                )
            };
            // SAFETY: the buffer begins with this struct.
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let (all, listed) = (list.NumberOfAssignedProcesses, list.NumberOfProcessIdsInList as usize);
            if all as usize > listed && room < 1 << 16 {
                room *= 4;
                continue;
            }
            if known == 0 {
                return Vec::new();
            }
            return buffer[1..=listed].iter().filter_map(|&id| Some((id as u32, name(id as u32)?))).collect();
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
