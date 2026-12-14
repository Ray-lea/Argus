//! Whether Argus started with standard rights could keep its records in a
//! folder an elevated run picks (GitHub issue 327). Run as administrator,
//! Argus can write folders such as one under Program Files that the same
//! account's standard token cannot; the setting is shared, so every later
//! start without elevation would record nothing there.

use std::fs::File;
use std::io;
use std::path::Path;

/// The folder is writable by this elevated run but not by Argus started
/// with the account's standard rights.
#[derive(Debug)]
pub struct StandardRightsDenied;

impl std::fmt::Display for StandardRightsDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not writable with the account's standard rights")
    }
}

impl std::error::Error for StandardRightsDenied {}

/// Whether `error` refused a folder that only an elevated run could write.
pub fn denied_to_standard_rights(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<StandardRightsDenied>())
}

/// When this run is elevated with a split token, checks that the account's
/// standard token may add files and folders to `dir` and read, write and
/// delete `probe`: a file this run just made there, as the records a move
/// copies in will be. What cannot be told lets the folder through: the check
/// only spares a choice that would record nothing.
#[cfg(windows)]
pub(super) fn check(dir: &Path, probe: &File) -> io::Result<()> {
    let Some(token) = crate::privilege::standard_token() else {
        return Ok(());
    };
    match imp::allowed(dir, probe, token.0) {
        Ok(true) => Ok(()),
        Ok(false) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            StandardRightsDenied,
        )),
        Err(e) => {
            crate::diagnostics::file_failure("history standard rights check", dir, &e);
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub(super) fn check(_dir: &Path, _probe: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
pub(super) mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION,
        GetKernelObjectSecurity, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR,
    };
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_ALL_ACCESS, FILE_APPEND_DATA,
        FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_DATA, FILE_WRITE_DATA, READ_CONTROL,
    };
    use windows::core::BOOL;

    /// What the recorder, maintenance and moves do in the folder: list it,
    /// make day files and the staging folder of a move.
    const FOLDER: u32 = FILE_LIST_DIRECTORY.0 | FILE_ADD_FILE.0 | FILE_ADD_SUBDIRECTORY.0;
    /// What they do to a record: read it, append to it.
    const RECORD: u32 = FILE_READ_DATA.0 | FILE_WRITE_DATA.0 | FILE_APPEND_DATA.0;

    /// Whether `token` may use `dir` and keep `probe`, a file in it: delete
    /// it too, by its own access or the folder's right to delete children.
    pub(in crate::history) fn allowed(dir: &Path, probe: &File, token: HANDLE) -> io::Result<bool> {
        let folder = security(&open_folder(dir)?)?;
        if !access(&folder, token, FOLDER)? {
            return Ok(false);
        }
        let file = security(probe)?;
        Ok(access(&file, token, RECORD)?
            && (access(&file, token, DELETE.0)? || access(&folder, token, FILE_DELETE_CHILD.0)?))
    }

    /// Whether `token` may list `dir` and add files and folders to it.
    #[cfg(test)]
    pub(in crate::history) fn folder_allowed(dir: &Path, token: HANDLE) -> io::Result<bool> {
        access(&security(&open_folder(dir)?)?, token, FOLDER)
    }

    fn open_folder(dir: &Path) -> io::Result<File> {
        OpenOptions::new()
            .access_mode(READ_CONTROL.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(dir)
    }

    /// The owner, group, DACL and integrity label of an open file or folder,
    /// all that `AccessCheck` weighs.
    fn security(object: &File) -> io::Result<Vec<u64>> {
        let parts = (OWNER_SECURITY_INFORMATION
            | GROUP_SECURITY_INFORMATION
            | DACL_SECURITY_INFORMATION
            | LABEL_SECURITY_INFORMATION)
            .0;
        let handle = HANDLE(object.as_raw_handle());
        let mut size = 0u32;
        let _ = unsafe { GetKernelObjectSecurity(handle, parts, None, 0, &mut size) };
        if size == 0 || size > 64 * 1024 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
        unsafe { GetKernelObjectSecurity(handle, parts, Some(descriptor), size, &mut size) }?;
        Ok(buffer)
    }

    fn access(descriptor: &[u64], token: HANDLE, wanted: u32) -> io::Result<bool> {
        let mapping = GENERIC_MAPPING {
            GenericRead: FILE_GENERIC_READ.0,
            GenericWrite: FILE_GENERIC_WRITE.0,
            GenericExecute: FILE_GENERIC_EXECUTE.0,
            GenericAll: FILE_ALL_ACCESS.0,
        };
        let mut privileges = [0u64; 32];
        let mut length = size_of_val(&privileges) as u32;
        let mut granted = 0;
        let mut allowed = BOOL::default();
        unsafe {
            AccessCheck(
                PSECURITY_DESCRIPTOR(descriptor.as_ptr().cast_mut().cast()),
                token,
                wanted,
                &mapping,
                Some(privileges.as_mut_ptr().cast()),
                &mut length,
                &mut granted,
                &mut allowed,
            )
        }?;
        Ok(allowed.as_bool() && granted & wanted == wanted)
    }
}
