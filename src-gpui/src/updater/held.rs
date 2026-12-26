//! The kept installer held in place from its signature check until it starts,
//! and the real path it starts from.

use std::fs;
use std::path::{Path, PathBuf};

/// The kept installer, from its signature check until it has started. The
/// file stays open without write or delete sharing: it cannot be written,
/// renamed or replaced meanwhile, and no folder above it can be renamed
/// while it is open; a folder with something in it cannot become a
/// junction either. The installer starts from that real path rather than
/// the one it was opened by, where a link (the junction that moving AppData
/// to another drive leaves, say) can be pointed elsewhere at any time.
///
/// Not covered: after the last look (`Held::new`) and before the shell opens
/// the path, the file itself can still be made a reparse point, through a
/// handle that only writes attributes (share modes do not keep that out).
/// One that sends the open elsewhere, a symbolic link, takes the privilege
/// to create symbolic links or developer mode. Closing that gap would mean
/// starting the installer from a place the user cannot write, which only a
/// privileged helper could provide.
pub(super) struct Held {
    _file: fs::File,
    /// The real path, in the form the shell is given.
    pub(super) path: PathBuf,
}

impl Held {
    /// Holds `file`, opened by the path `opened`. Fails with
    /// ERROR_STOPPED_ON_SYMLINK where the real path passes a reparse point
    /// (a link's target can change while the file is open), or the file is
    /// no longer what that path leads to.
    pub(super) fn new(file: fs::File, opened: &Path) -> std::io::Result<Self> {
        let real = final_path(&file)?;
        no_links_on(&real)?;
        let path = opened
            .file_name()
            .and_then(|name| launch_path(&real, name))
            .ok_or_else(linked)?;
        // Again, right before the installer starts.
        if final_path(&file)? != real || reparse_point(&file)? {
            return Err(linked());
        }
        Ok(Self { _file: file, path })
    }
}

/// Where an open file is, every link on the way resolved: `\\?\C:\…`, or
/// `\\?\UNC\…` on a network share.
fn final_path(file: &fs::File) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
        VOLUME_NAME_DOS,
    };
    let mut buffer = vec![0u16; 512];
    loop {
        let length = unsafe {
            GetFinalPathNameByHandleW(
                HANDLE(file.as_raw_handle()),
                &mut buffer,
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            )
        } as usize;
        if length == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // A buffer too small gets the length it needs, the null included.
        if length < buffer.len() {
            buffer.truncate(length);
            return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer)));
        }
        buffer.resize(length, 0);
    }
}

/// Fails where a folder on the real path `real` is a reparse point, a link
/// or a volume mounted on a folder say: the open file keeps the folders from
/// being renamed, not a link's target from changing. Only attributes are
/// read, which takes no access a folder could deny and no handle that could
/// get in another program's way.
fn no_links_on(real: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    for folder in real.ancestors().skip(1) {
        let attributes = fs::symlink_metadata(folder)?.file_attributes();
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || attributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0
        {
            return Err(linked());
        }
    }
    Ok(())
}

/// Whether `file` is a reparse point. One set after the file was opened,
/// through a handle that only writes attributes (share modes do not keep
/// that out), can make its path lead elsewhere.
fn reparse_point(file: &fs::File) -> std::io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    Ok(file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0)
}

/// The real path `real` (`\\?\…`) in the usual form the shell is given:
/// only if that form leads to the same place (it drops the trailing dot of
/// a folder's name, for one) and the file is still called `name`, whose
/// type decides what the shell does with it.
fn launch_path(real: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let mut parts = real.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return None;
    };
    let mut path = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = std::ffi::OsString::from(r"\\");
            unc.push(server);
            unc.push(r"\");
            unc.push(share);
            PathBuf::from(unc)
        }
        _ => return None,
    };
    path.extend(parts);
    let same = std::path::absolute(&path).is_ok_and(|usual| usual == path);
    let named = path
        .file_name()
        .is_some_and(|own| own.eq_ignore_ascii_case(name));
    (same && named).then_some(path)
}

/// Why a checked installer is not started: the way to it passes a link.
fn linked() -> std::io::Error {
    use windows::Win32::Foundation::ERROR_STOPPED_ON_SYMLINK;
    std::io::Error::from_raw_os_error(ERROR_STOPPED_ON_SYMLINK.0 as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::tests::Scratch;

    fn set_reparse_point(path: &Path, access: u32, data: &[u8]) {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;
        let handle = fs::OpenOptions::new()
            .access_mode(access)
            // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
            .custom_flags(0x0220_0000)
            .open(path)
            .unwrap();
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(handle.as_raw_handle()),
                // FSCTL_SET_REPARSE_POINT
                0x0009_00a4,
                Some(data.as_ptr().cast()),
                data.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .unwrap();
    }

    /// Makes `link` a directory junction to `target`, or points it there
    /// again: a junction needs no privilege, unlike a symbolic link.
    fn junction(link: &Path, target: &Path) {
        let _ = fs::create_dir(link);
        let substitute: Vec<u16> = format!(r"\??\{}", target.display())
            .encode_utf16()
            .collect();
        let length = (substitute.len() * 2) as u16;
        // IO_REPARSE_TAG_MOUNT_POINT, then the name offsets and lengths.
        let mut data = 0xa000_0003u32.to_le_bytes().to_vec();
        for value in [length + 12, 0, 0, length, length + 2, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in substitute.into_iter().chain([0, 0]) {
            data.extend_from_slice(&value.to_le_bytes());
        }
        // GENERIC_WRITE
        set_reparse_point(link, 0x4000_0000, &data);
    }

    /// Opens the installer as `launch` does.
    fn open_installer(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
            .open(path)
            .unwrap()
    }

    /// The installer starts from where the checked file is: a link on the
    /// way there (the junction that moving AppData leaves, say) can be
    /// pointed elsewhere after the check. The open file keeps itself and
    /// the folders on its real path in place, with no handle on them.
    #[test]
    fn the_installer_that_starts_is_the_one_checked() {
        let scratch = Scratch::new("update-launch");
        let name = "Argus_1.2.3_x64-setup.exe";
        scratch.installer("real", name, b"checked");
        scratch.installer("other", name, b"swapped");
        let link = scratch.0.join("link");
        junction(&link, &scratch.0.join("real"));
        let opened = link.join("updates").join(name);
        let held = Held::new(open_installer(&opened), &opened).unwrap();

        junction(&link, &scratch.0.join("other"));
        assert_eq!(fs::read(&opened).unwrap(), b"swapped");
        assert_eq!(fs::read(&held.path).unwrap(), b"checked");
        assert!(fs::rename(scratch.0.join("real"), scratch.0.join("moved")).is_err());
        let updates = held.path.parent().unwrap();
        assert!(fs::rename(updates, updates.with_file_name("moved")).is_err());
        assert!(
            fs::OpenOptions::new()
                .append(true)
                .open(&held.path)
                .is_err()
        );
    }

    /// A folder on the real path that is a link fails: its target could
    /// change while the file is open.
    #[test]
    fn folders_that_are_links_are_refused() {
        let scratch = Scratch::new("update-folders");
        let name = "Argus_1.2.3_x64-setup.exe";
        let real = fs::canonicalize(scratch.installer("real", name, b"checked")).unwrap();
        no_links_on(&real).unwrap();
        junction(&scratch.0.join("link"), &scratch.0.join("real"));
        let through = fs::canonicalize(&scratch.0)
            .unwrap()
            .join("link")
            .join("updates")
            .join(name);
        assert_eq!(
            no_links_on(&through).unwrap_err().raw_os_error(),
            linked().raw_os_error()
        );
    }

    /// The shell gets the real path in its usual form, as long as that form
    /// leads to the same place and still names the installer.
    #[test]
    fn the_shell_gets_the_real_path_in_its_usual_form() {
        let name = std::ffi::OsStr::new("Argus_1.2.3_x64-setup.exe");
        let usual = |real: &str| launch_path(Path::new(real), name);
        for (real, expected) in [
            (
                r"\\?\C:\Users\a\AppData\Local\dev.argus.taskmanager\updates\Argus_1.2.3_x64-setup.exe",
                r"C:\Users\a\AppData\Local\dev.argus.taskmanager\updates\Argus_1.2.3_x64-setup.exe",
            ),
            // AppData moved to another drive, or kept on a network share.
            (
                r"\\?\D:\Local\updates\Argus_1.2.3_x64-setup.exe",
                r"D:\Local\updates\Argus_1.2.3_x64-setup.exe",
            ),
            (
                r"\\?\UNC\server\share\Local\updates\Argus_1.2.3_x64-setup.exe",
                r"\\server\share\Local\updates\Argus_1.2.3_x64-setup.exe",
            ),
            (
                r"\\?\C:\updates\argus_1.2.3_X64-SETUP.EXE",
                r"C:\updates\argus_1.2.3_X64-SETUP.EXE",
            ),
        ] {
            assert_eq!(usual(real).as_deref(), Some(Path::new(expected)), "{real}");
        }
        for real in [
            // Another name: the shell would take it for another type of file.
            r"\\?\C:\updates\Argus_1.2.3_x64-setup.scr",
            // In the usual form the folder "a." is "a", another folder.
            r"\\?\C:\a.\updates\Argus_1.2.3_x64-setup.exe",
            // No usual form.
            r"\\?\Volume{6ec3ebe2-0000-0000-0000-100000000000}\updates\Argus_1.2.3_x64-setup.exe",
            r"C:\updates\Argus_1.2.3_x64-setup.exe",
        ] {
            assert_eq!(usual(real), None, "{real}");
        }
    }

    /// A file that became a reparse point after it was opened may lead
    /// elsewhere by its path: it is not started.
    #[test]
    fn an_installer_turned_into_a_link_is_not_started() {
        let scratch = Scratch::new("update-tagged");
        let path = scratch.installer("real", "Argus_1.2.3_x64-setup.exe", b"checked");
        let file = open_installer(&path);
        // A third-party tag no filter handles, set through a handle that
        // only writes attributes: share modes do not keep that out.
        let mut data = 0x0000_1234u32.to_le_bytes().to_vec();
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&[0x41; 16]);
        data.extend_from_slice(b"test");
        // FILE_WRITE_ATTRIBUTES
        set_reparse_point(&path, 0x0100, &data);
        assert!(Held::new(file, &path).is_err());
    }
}
