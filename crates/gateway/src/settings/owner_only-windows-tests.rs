//! Reading back one file's access list, for the tests of S-2.13.

use super::User;
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::ptr;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::ACCESS_ALLOWED_ACE;
use windows_sys::Win32::Security::ACL;
use windows_sys::Win32::Security::ACL_SIZE_INFORMATION;
use windows_sys::Win32::Security::AclSizeInformation;
use windows_sys::Win32::Security::Authorization::GetSecurityInfo;
use windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT;
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::Security::EqualSid;
use windows_sys::Win32::Security::GetAce;
use windows_sys::Win32::Security::GetAclInformation;
use windows_sys::Win32::Security::GetSecurityDescriptorControl;
use windows_sys::Win32::Security::PSECURITY_DESCRIPTOR;
use windows_sys::Win32::Security::SE_DACL_PROTECTED;
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
/// An entry that allows access (`ACCESS_ALLOWED_ACE_TYPE`).
const ALLOWED: u8 = 0;

/// Whether `path`'s access list is protected and holds one entry: full
/// access for the account running this process.
pub(crate) fn only_owner(path: &Path) -> io::Result<bool> {
    only_owner_file(&File::open(path)?)
}

/// [`only_owner`] for the open file `file`, read with `GetSecurityInfo`.
#[expect(unsafe_code, reason = "reads one file's access list back for a test")]
pub(crate) fn only_owner_file(file: &File) -> io::Result<bool> {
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
        return Err(io::Error::other(format!("GetSecurityInfo: {status}")));
    }
    let mut control = 0u16;
    let mut revision = 0u32;
    // SAFETY: `descriptor` is the one Windows gave above.
    let read =
        unsafe { GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision) };
    let protected = read != 0 && control & SE_DACL_PROTECTED != 0;
    let mut info = ACL_SIZE_INFORMATION::default();
    // SAFETY: `dacl` points into `descriptor`; `info` is the right size.
    let sized = unsafe {
        GetAclInformation(
            dacl,
            (&raw mut info).cast::<c_void>(),
            u32::try_from(size_of::<ACL_SIZE_INFORMATION>()).unwrap(),
            AclSizeInformation,
        )
    };
    let mut entry: *mut c_void = ptr::null_mut();
    // SAFETY: `dacl` is valid; entry 0 exists when the count is 1.
    let one = sized != 0 && info.AceCount == 1 && unsafe { GetAce(dacl, 0, &raw mut entry) } != 0;
    let owner = one && {
        let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: `entry` is the list's first entry, which Windows gave.
        unsafe {
            (*entry).Header.AceType == ALLOWED
                && (*entry).Mask == FILE_ALL_ACCESS
                && EqualSid((&raw mut (*entry).SidStart).cast::<c_void>(), user.sid()) != 0
        }
    };
    // SAFETY: `descriptor` was allocated by GetSecurityInfo.
    unsafe {
        LocalFree(descriptor);
    }
    Ok(protected && owner)
}
