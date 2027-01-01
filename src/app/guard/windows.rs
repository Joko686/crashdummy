//! Two restrictions, because neither is enough by itself.
//!
//! A write-restricted token: Windows checks every write twice, once as usual and once with
//! a short list of identities, and both must allow it. The list holds an identity that was
//! made up for this test and that only the test directory knows. The user is not on it.
//! But deleting a file does not count as a write here.
//!
//! Low integrity: nothing can be changed or deleted that is not marked as open to such
//! programs. The user's `AppData\LocalLow` is, but there the first restriction still
//! forbids to write. What remains is that files in there can be deleted, which
//! [`Inner::check`] looks for.
//!
//! The apps also get a desktop of their own. Their windows open there, out of sight, and do
//! not take the keyboard away from whoever works on the computer.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::rc::Rc;

use windows_sys::Win32::Foundation::{GENERIC_ALL, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    ACL, CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, GetLengthSid,
    GetSecurityDescriptorDacl, GetTokenInformation, ImpersonateLoggedOnUser, LABEL_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSID, RevertToSelf, SID_AND_ATTRIBUTES, SetFileSecurityW,
    SetTokenInformation, SetUserObjectSecurity, TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS,
    TOKEN_MANDATORY_LABEL, TOKEN_USER, TokenDefaultDacl, TokenGroups, TokenIntegrityLevel, TokenUser,
    WRITE_RESTRICTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, WRITE_DAC,
    WRITE_OWNER,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_CREATE_SUB_KEY, KEY_SET_VALUE, RegCloseKey, RegOpenKeyExW,
};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, HDESK};
use windows_sys::Win32::System::SystemServices::{SE_GROUP_INTEGRITY, SE_GROUP_LOGON_ID};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::winproc::wide;

#[derive(Debug)]
pub struct Inner {
    token: OwnedHandle,
    desktop: Rc<Desktop>,
    /// Files that the app would be able to delete.
    exposed: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct Desktop {
    handle: HDESK,
    name: String,
}

impl Inner {
    pub fn new(allowed: &Path) -> Result<Self, String> {
        let failed = |what: &str| {
            let what = what.to_owned();
            move |error: io::Error| format!("{what}: {error}")
        };
        let own = own_token().map_err(failed("cannot read the rights of this program"))?;
        let user = user(&own).map_err(failed("cannot read the rights of this program"))?;
        let identity = made_up_identity();

        fs::create_dir(allowed).map_err(failed("cannot create the test directory"))?;
        // Full access for the user, the system and the made-up identity, also for everything
        // that gets created in there.
        let rights = format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;{identity})");
        let what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        set_rights(allowed, what, &rights)
            .and_then(|()| set_rights(allowed, LABEL_SECURITY_INFORMATION, "S:(ML;OICI;NW;;;LW)"))
            .map_err(failed("cannot give the app a directory to write to"))?;

        let token = restricted(&own, &user, &identity).map_err(failed("cannot restrict the app"))?;
        let desktop = Desktop::new().map_err(failed("cannot create a desktop for the app"))?;
        let mut exposed = Vec::new();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            files(&Path::new(&local).with_file_name("LocalLow"), &mut exposed);
        }
        let inner = Inner { token, desktop: Rc::new(desktop), exposed };
        if as_app(&inner, can_change_registry).map_err(failed("cannot try the restrictions out"))? {
            return Err("an app could still change your settings in the registry".to_owned());
        }
        Ok(inner)
    }

    /// `Err` if the app has deleted something that it should not even have been able to touch.
    pub fn check(&self) -> Result<(), String> {
        match self
            .exposed
            .iter()
            .find(|file| fs::symlink_metadata(file).is_err_and(|e| e.kind() == io::ErrorKind::NotFound))
        {
            None => Ok(()),
            Some(file) => Err(format!(
                "{} was deleted during the test, by the app or by another program",
                file.display()
            )),
        }
    }

    pub fn token(&self) -> HANDLE {
        self.token.as_raw_handle()
    }

    pub fn desktop(&self) -> Rc<Desktop> {
        Rc::clone(&self.desktop)
    }
}

/// Asks for the rights to change something in `dir`, as the app would. Nothing is changed.
/// `Err` if that could not be tried out.
pub fn can_write(inner: &Inner, dir: &Path) -> Result<bool, String> {
    // One by one: a request for several rights fails if a single one is missing.
    for right in [FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD, DELETE, WRITE_DAC, WRITE_OWNER] {
        let open =
            || fs::OpenOptions::new().access_mode(right).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir);
        match as_app(inner, open).map_err(|error| format!("cannot try the restrictions out: {error}"))? {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(format!("cannot tell whether {} is safe: {error}", dir.display())),
        }
    }
    Ok(false)
}

/// Collects the files below `dir`, except for those that other programs come and go with.
fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if ["cache", "temp", "tmp", "log"].iter().any(|word| name.contains(word)) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => files(&entry.path(), found),
            Ok(_) => found.push(entry.path()),
            Err(_) => {}
        }
    }
}

/// Lets this thread have the rights of the app for a moment.
fn as_app<T>(inner: &Inner, action: impl FnOnce() -> T) -> io::Result<T> {
    // SAFETY: the token is open and was made from our own, which needs no special right.
    if unsafe { ImpersonateLoggedOnUser(inner.token()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = action();
    // SAFETY: ends what was begun above.
    if unsafe { RevertToSelf() } == 0 {
        // Going on with the wrong rights would make everything else fail in strange ways.
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

fn can_change_registry() -> bool {
    let name = wide("Software".as_ref());
    let mut key: HKEY = null_mut();
    // SAFETY: the name ends with a zero, and the key is closed if it was opened.
    unsafe {
        let opened =
            RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_SET_VALUE | KEY_CREATE_SUB_KEY, &mut key);
        if opened == 0 {
            RegCloseKey(key);
        }
        opened == 0
    }
}

fn own_token() -> io::Result<OwnedHandle> {
    let mut token: HANDLE = null_mut();
    // SAFETY: the process handle is always valid; the token is checked and then owned.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(token))
    }
}

fn random() -> u32 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0) as u32
}

/// An identity in the form of a local account that does not exist.
fn made_up_identity() -> String {
    format!("S-1-5-21-{}-{}-{}-{}", random(), random(), random(), 1000 + random() % 1_000_000)
}

/// Memory from the system that has to be given back.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a function that says to free it like this.
        unsafe { LocalFree(self.0) };
    }
}

/// `usize` for the alignment.
fn token_information(token: &OwnedHandle, class: i32) -> io::Result<Vec<usize>> {
    let mut size = 0;
    // SAFETY: the documented way to ask for the size; it fails on purpose.
    unsafe { GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut size) };
    let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>()).max(1)];
    // SAFETY: the buffer has the size that was asked for.
    let known = unsafe {
        GetTokenInformation(token.as_raw_handle(), class, buffer.as_mut_ptr().cast(), size, &mut size)
    };
    if known == 0 { Err(io::Error::last_os_error()) } else { Ok(buffer) }
}

/// The identity of the user as text.
fn user(token: &OwnedHandle) -> io::Result<String> {
    let buffer = token_information(token, TokenUser)?;
    let mut text = null_mut();
    // SAFETY: the buffer holds a `TOKEN_USER`, whose pointer leads into the buffer; the text
    // ends with a zero and is freed after it was copied.
    unsafe {
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _free = Local(text.cast());
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)))
    }
}

fn identity(text: &str) -> io::Result<Local> {
    let mut sid: PSID = null_mut();
    // SAFETY: the text ends with a zero; the result is checked and then owned.
    if unsafe { ConvertStringSidToSidW(wide(text.as_ref()).as_ptr(), &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Local(sid))
}

fn rights(text: &str) -> io::Result<Local> {
    let mut descriptor = null_mut();
    // SAFETY: the text ends with a zero; the result is checked and then owned.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(text.as_ref()).as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if converted == 0 { Err(io::Error::last_os_error()) } else { Ok(Local(descriptor)) }
}

fn set_rights(dir: &Path, what: u32, text: &str) -> io::Result<()> {
    let descriptor = rights(text)?;
    let dir = wide(dir.as_os_str());
    // SAFETY: the path ends with a zero and the descriptor is valid until after the call.
    if unsafe { SetFileSecurityW(dir.as_ptr(), what, descriptor.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn restricted(own: &OwnedHandle, user: &str, made_up: &str) -> io::Result<OwnedHandle> {
    // Everyone and the session are needed for what every program uses, such as the null
    // device, the desktop and network connections.
    let known = [identity(made_up)?, identity("S-1-1-0")?, identity("S-1-5-12")?];
    let groups = token_information(own, TokenGroups)?;
    let mut list: Vec<SID_AND_ATTRIBUTES> =
        known.iter().map(|sid| SID_AND_ATTRIBUTES { Sid: sid.0, Attributes: 0 }).collect();
    // SAFETY: the buffer holds a `TOKEN_GROUPS` with as many entries as it says.
    let groups = unsafe {
        let groups = groups.as_ptr().cast::<TOKEN_GROUPS>();
        std::slice::from_raw_parts(
            (&raw const (*groups).Groups).cast::<SID_AND_ATTRIBUTES>(),
            (*groups).GroupCount as usize,
        )
    };
    let logon = SE_GROUP_LOGON_ID as u32;
    list.extend(
        groups
            .iter()
            .filter(|group| group.Attributes & logon == logon)
            .map(|group| SID_AND_ATTRIBUTES { Sid: group.Sid, Attributes: 0 }),
    );
    let mut token: HANDLE = null_mut();
    // SAFETY: the list and everything it points to live until after the call; the result is
    // checked and then owned.
    let token = unsafe {
        let made = CreateRestrictedToken(
            own.as_raw_handle(),
            WRITE_RESTRICTED | DISABLE_MAX_PRIVILEGE,
            0,
            null(),
            0,
            null(),
            list.len() as u32,
            list.as_ptr(),
            &mut token,
        );
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(token)
    };
    // What the app creates without saying who may use it, such as events and shared memory,
    // has to be usable for the app itself.
    let descriptor = rights(&format!("D:(A;;GA;;;{user})(A;;GA;;;SY)(A;;GA;;;{made_up})"))?;
    let (mut present, mut defaulted) = (0, 0);
    let mut acl: *mut ACL = null_mut();
    // SAFETY: the descriptor is valid, and the list it contains is copied by the last call.
    unsafe {
        if GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) == 0 {
            return Err(io::Error::last_os_error());
        }
        let default = TOKEN_DEFAULT_DACL { DefaultDacl: acl };
        let size = size_of::<TOKEN_DEFAULT_DACL>() as u32;
        if SetTokenInformation(token.as_raw_handle(), TokenDefaultDacl, (&raw const default).cast(), size)
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        let low = identity("S-1-16-4096")?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES { Sid: low.0, Attributes: SE_GROUP_INTEGRITY as u32 },
        };
        let size = size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(low.0);
        if SetTokenInformation(token.as_raw_handle(), TokenIntegrityLevel, (&raw const label).cast(), size)
            == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(token)
}

impl Desktop {
    fn new() -> io::Result<Self> {
        let name = format!("crashdummy-{}-{:08x}", std::process::id(), random());
        // SAFETY: the name ends with a zero, all other pointers may be null; the result is
        // checked and then owned.
        let handle =
            unsafe { CreateDesktopW(wide(name.as_ref()).as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let desktop = Desktop { handle, name };
        let label = rights("S:(ML;;NW;;;LW)")?;
        // SAFETY: the handle is open and the descriptor is valid until after the call.
        if unsafe { SetUserObjectSecurity(handle, &LABEL_SECURITY_INFORMATION, label.0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(desktop)
    }

    pub fn handle(&self) -> HDESK {
        self.handle
    }

    /// As in `STARTUPINFO`.
    pub fn path(&self) -> String {
        format!("WinSta0\\{}", self.name)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateDesktopW` and is closed only here.
        unsafe { CloseDesktop(self.handle) };
    }
}
