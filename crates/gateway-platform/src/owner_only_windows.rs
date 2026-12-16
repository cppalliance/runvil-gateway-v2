//! Windows: a new file made by `CreateFileW` with its own access list from
//! the start: a single entry for the account running the Gateway, protected
//! from its folder's inherited entries, and no sharing while it is open.

#[cfg(any(test, feature = "test-support"))]
use crate::error::PlatformError;
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::FromRawHandle as _;
use std::path::Path;
use std::ptr;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, GetLengthSid, GetTokenInformation,
    InitializeAcl, InitializeSecurityDescriptor, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR, SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `SECURITY_DESCRIPTOR_REVISION`.
const DESCRIPTOR_REVISION: u32 = 1;

/// `path` as a wide string ending with a nul.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// A buffer of at least `bytes` bytes, aligned for Windows' structures, and
/// its length in bytes.
fn aligned(bytes: usize) -> io::Result<(Vec<u64>, u32)> {
    let buffer = vec![0u64; bytes.div_ceil(8)];
    let length = u32::try_from(buffer.len() * 8).map_err(io::Error::other)?;
    Ok((buffer, length))
}

/// The account running this process, as Windows' `TOKEN_USER` record.
pub(super) struct User(Vec<u64>);

impl User {
    /// The account running this process.
    pub(super) fn current() -> io::Result<Self> {
        let mut token: HANDLE = ptr::null_mut();
        #[expect(
            unsafe_code,
            reason = "OpenProcessToken opens this process's own token to read who runs it"
        )]
        // SAFETY: `GetCurrentProcess` gives this process's pseudo-handle;
        // `token` is a valid place for the handle.
        let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
        if opened == 0 {
            return Err(io::Error::last_os_error());
        }
        let user = Self::of(token);
        #[expect(unsafe_code, reason = "CloseHandle closes the token opened above")]
        // SAFETY: `token` is the handle opened above, closed once.
        unsafe {
            CloseHandle(token);
        }
        user
    }

    /// The account of `token`.
    fn of(token: HANDLE) -> io::Result<Self> {
        let mut needed = 0u32;
        #[expect(
            unsafe_code,
            reason = "GetTokenInformation with no buffer says how big the user record is"
        )]
        // SAFETY: `token` is open with TOKEN_QUERY; a null buffer of length 0
        // only asks for the size, written to `needed`.
        unsafe {
            GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &raw mut needed);
        }
        let (mut buffer, length) = aligned(usize::try_from(needed).map_err(io::Error::other)?)?;
        #[expect(
            unsafe_code,
            reason = "GetTokenInformation writes the user record into the buffer"
        )]
        // SAFETY: `buffer` holds `length` bytes, aligned for TOKEN_USER.
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast::<c_void>(),
                length,
                &raw mut needed,
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buffer))
    }

    /// A pointer to the account's SID, valid for the life of `self`.
    pub(super) fn sid(&self) -> PSID {
        #[expect(
            unsafe_code,
            reason = "reads the SID pointer from the TOKEN_USER record Windows wrote"
        )]
        // SAFETY: the buffer holds the TOKEN_USER that `GetTokenInformation`
        // wrote, aligned for it; its SID points inside the same buffer.
        unsafe {
            (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid
        }
    }
}

/// Makes the new file `path` with an access list for the current account only
/// and no sharing while open.
pub(super) fn create(path: &Path) -> io::Result<File> {
    let user = User::current()?;
    let sid = user.sid();
    #[expect(unsafe_code, reason = "GetLengthSid measures the account's SID")]
    // SAFETY: `sid` is the valid SID inside `user`, which outlives this call.
    let sid_length = unsafe { GetLengthSid(sid) };
    // `ACCESS_ALLOWED_ACE` ends with `SidStart`, a `u32` standing for the
    // first 4 bytes of the SID; the SID's full length replaces those 4 bytes.
    let size = size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>()
        + usize::try_from(sid_length).map_err(io::Error::other)?;
    let (mut acl_buffer, length) = aligned(size)?;
    let acl = acl_buffer.as_mut_ptr().cast::<ACL>();
    #[expect(
        unsafe_code,
        reason = "InitializeAcl makes an empty access list in the buffer"
    )]
    // SAFETY: `acl` points at `length` writable bytes, aligned for ACL.
    let made = unsafe { InitializeAcl(acl, length, ACL_REVISION) };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    #[expect(
        unsafe_code,
        reason = "AddAccessAllowedAce adds the account's one entry to the access list"
    )]
    // SAFETY: `acl` was made above with room for this entry; `sid` is valid.
    let added = unsafe { AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS, sid) };
    if added == 0 {
        return Err(io::Error::last_os_error());
    }
    let (mut descriptor_buffer, _) = aligned(size_of::<SECURITY_DESCRIPTOR>())?;
    let descriptor = descriptor_buffer.as_mut_ptr().cast::<c_void>();
    #[expect(
        unsafe_code,
        reason = "makes a security descriptor holding the access list and marks it protected"
    )]
    // SAFETY: `descriptor` points at room for a SECURITY_DESCRIPTOR, aligned
    // for it; `acl` is the valid list above, which outlives the descriptor's
    // use below.
    let described = unsafe {
        InitializeSecurityDescriptor(descriptor, DESCRIPTOR_REVISION) != 0
            && SetSecurityDescriptorDacl(descriptor, 1, acl, 0) != 0
            && SetSecurityDescriptorControl(descriptor, SE_DACL_PROTECTED, SE_DACL_PROTECTED) != 0
    };
    if !described {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let name = wide(path);
    #[expect(
        unsafe_code,
        reason = "CreateFileW makes the new file with its access list from the start"
    )]
    // SAFETY: `name` ends with a nul; `attributes` and the descriptor and
    // list it points at live through the call.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_GENERIC_WRITE,
            FILE_SHARE_NONE,
            &raw const attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    drop((acl_buffer, descriptor_buffer));
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    #[expect(
        unsafe_code,
        reason = "the new file's handle is handed to a File, which closes it"
    )]
    // SAFETY: `handle` is a valid file handle owned by no one else.
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// Whether `path`'s access list is protected and has one entry, giving full
/// access to the account running this process and to no one else.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn only_owner(path: &Path) -> io::Result<bool> {
    only_owner_io(&File::open(path)?)
}

/// [`only_owner`] on an open `file`, so a test can check before closing it.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn only_owner_file(file: &File) -> Result<bool, PlatformError> {
    only_owner_io(file).map_err(PlatformError::from)
}

#[cfg(any(test, feature = "test-support"))]
#[expect(unsafe_code, reason = "reads one file's access list back for a test")]
fn only_owner_io(file: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
        GetAclInformation, GetSecurityDescriptorControl, PSECURITY_DESCRIPTOR,
    };
    const ALLOWED: u8 = 0;

    let user = User::current()?;
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    // SAFETY: the handle is the open file's; the out pointers are valid.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut dacl,
            ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    let matches = (|| {
        if dacl.is_null() {
            return Ok(false);
        }
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: `descriptor` was allocated by `GetSecurityInfo` above.
        if unsafe { GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 {
            return Ok(false);
        }
        let mut size = ACL_SIZE_INFORMATION::default();
        let size_len =
            u32::try_from(size_of::<ACL_SIZE_INFORMATION>()).map_err(io::Error::other)?;
        // SAFETY: `dacl` points inside `descriptor`; `size` is writable.
        if unsafe {
            GetAclInformation(
                dacl,
                (&raw mut size).cast::<c_void>(),
                size_len,
                AclSizeInformation,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if size.AceCount != 1 {
            return Ok(false);
        }
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: `dacl` has 1 ACE (`AceCount == 1`).
        if unsafe { GetAce(dacl, 0, &raw mut ace) } == 0 || ace.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `ace` points to the ACE header inside `dacl`.
        let header = unsafe { *(ace.cast::<ACCESS_ALLOWED_ACE>()) };
        if header.Header.AceType != ALLOWED || header.Mask != FILE_ALL_ACCESS {
            return Ok(false);
        }
        // SAFETY: `SidStart` is the start of the SID inside the ACCESS_ALLOWED_ACE.
        let ace_sid: PSID =
            unsafe { (&raw mut (*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast() };
        // SAFETY: both SIDs are valid for the duration of this block.
        Ok(unsafe { EqualSid(ace_sid, user.sid()) } != 0)
    })();
    // SAFETY: `descriptor` was allocated by `GetSecurityInfo` and must be freed once.
    unsafe {
        LocalFree(descriptor.cast());
    }
    matches
}
