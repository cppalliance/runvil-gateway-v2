//! Windows: a new file made by `CreateFileW` with its own access list from
//! the start: a single entry for the account running the Gateway, protected
//! from its folder's inherited entries, and no sharing while it is open.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::FromRawHandle as _;
use std::path::Path;
use std::ptr;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Security::ACCESS_ALLOWED_ACE;
use windows_sys::Win32::Security::ACL;
use windows_sys::Win32::Security::ACL_REVISION;
use windows_sys::Win32::Security::AddAccessAllowedAce;
use windows_sys::Win32::Security::GetLengthSid;
use windows_sys::Win32::Security::GetTokenInformation;
use windows_sys::Win32::Security::InitializeAcl;
use windows_sys::Win32::Security::InitializeSecurityDescriptor;
use windows_sys::Win32::Security::PSID;
use windows_sys::Win32::Security::SE_DACL_PROTECTED;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Security::SECURITY_DESCRIPTOR;
use windows_sys::Win32::Security::SetSecurityDescriptorControl;
use windows_sys::Win32::Security::SetSecurityDescriptorDacl;
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::Security::TOKEN_USER;
use windows_sys::Win32::Security::TokenUser;
use windows_sys::Win32::Storage::FileSystem::CREATE_NEW;
use windows_sys::Win32::Storage::FileSystem::CreateFileW;
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_WRITE;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_NONE;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Threading::OpenProcessToken;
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

    /// The user record of the open token `token`.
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

    /// The account's security identifier, inside this record.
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

/// Makes the new file `path` (failing when anything is there, a link
/// included), open for writing and shared with no one, with an access list
/// that from the start holds one entry, full access for the account running
/// the Gateway, and nothing inherited from its folder.
pub(super) fn create(path: &Path) -> io::Result<File> {
    let user = User::current()?;
    let sid = user.sid();
    #[expect(unsafe_code, reason = "GetLengthSid measures the account's SID")]
    // SAFETY: `sid` is the valid SID inside `user`, which outlives this call.
    let sid_length = unsafe { GetLengthSid(sid) };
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

#[cfg(test)]
#[path = "owner_only-windows-tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) use tests::only_owner;
#[cfg(test)]
pub(crate) use tests::only_owner_file;
