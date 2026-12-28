//! Deletion-only access to retired runtime files. These handles confer no trust
//! on file contents and must never be used to authorize or launch a program.
//!
//! A pin keeps a directory from being renamed or deleted, but not from
//! becoming a junction: setting a reparse point takes only
//! FILE_WRITE_ATTRIBUTES, which no sharing mode denies, so whoever may change
//! a pinned directory can empty it and make it one. Below the volume root,
//! every name is therefore looked up in the directory pinned before it, never
//! along a path resolved again.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT,
    FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
    NTCREATEFILE_CREATE_DISPOSITION, NTCREATEFILE_CREATE_OPTIONS, NtCreateFile,
};
use windows::Win32::Foundation::{
    HANDLE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, DELETE, FILE_ACCESS_RIGHTS, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_MODE,
    FILE_SHARE_NONE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo, FileDispositionInfoEx,
    FileFullDirectoryInfo, FileFullDirectoryRestartInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx, OPEN_EXISTING, SYNCHRONIZE, SetFileInformationByHandle,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::core::{PCWSTR, PWSTR};

use crate::util::{Handle, Result, UNSAFE_PATH, wide, win};

const SHARE_ALL: FILE_SHARE_MODE =
    FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);

pub(crate) struct Directory {
    path: PathBuf,
    /// The volume root, then every directory below it down to this one.
    pins: Vec<Handle>,
}

impl Directory {
    pub(crate) fn open(path: &Path) -> Result<Option<Self>> {
        let opened = Self::pin(path);
        #[cfg(test)]
        let opened = tests::past_other_programs(opened, path);
        opened
    }

    fn pin(path: &Path) -> Result<Option<Self>> {
        if !path.is_absolute()
            || !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path
                .components()
                .any(|p| matches!(p, Component::CurDir | Component::ParentDir))
        {
            return Err(87);
        }
        let mut pins: Vec<Handle> = Vec::new();
        for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            // Pin every ancestor, including the volume root: none can be
            // renamed or deleted meanwhile.
            let opened = match pins.last() {
                None => unsafe {
                    CreateFileW(
                        PCWSTR(wide(&part.to_string_lossy()).as_ptr()),
                        FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0,
                        FILE_SHARE_READ,
                        None,
                        OPEN_EXISTING,
                        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                        None,
                    )
                }
                .map(Handle)
                .map_err(win),
                Some(parent) => open_in(
                    parent,
                    part.file_name().ok_or(87u32)?,
                    FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ,
                    FILE_OPEN,
                    FILE_OPEN_FOR_BACKUP_INTENT,
                ),
            };
            let handle = match opened {
                Ok(handle) => handle,
                Err(2 | 3) => return Ok(None),
                Err(code) => return Err(code),
            };
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            unsafe { GetFileInformationByHandle(handle.0, &mut info) }.map_err(win)?;
            if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
                || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0
            {
                return Err(UNSAFE_PATH);
            }
            pins.push(handle);
        }
        Ok(Some(Self {
            path: path.into(),
            pins,
        }))
    }

    /// The pinned directory itself: `open` pins at least the volume root.
    fn folder(&self) -> Result<&Handle> {
        self.pins.last().ok_or(87)
    }

    /// `name` as a single name in the directory, never a path or a stream.
    fn leaf(name: &str) -> Result<&OsStr> {
        let mut parts = Path::new(name).components();
        if name.contains([':', '/', '\\', '\0'])
            || !matches!(parts.next(), Some(Component::Normal(_)))
            || parts.next().is_some()
        {
            return Err(87);
        }
        Ok(OsStr::new(name))
    }

    /// The names in the directory that `wanted` picks, for `remove_file`.
    /// Nothing is opened: what a name stands for stays unknown.
    pub(crate) fn names(&self, wanted: impl Fn(&str) -> bool) -> Result<Vec<String>> {
        // A handle of its own, so that no two listings share a position.
        let listing = open_in(
            self.folder()?,
            OsStr::new(""),
            FILE_LIST_DIRECTORY,
            SHARE_ALL,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT,
        )?;
        let mut buffer = vec![0u64; 8 * 1024];
        let mut class = FileFullDirectoryRestartInfo;
        let mut names = Vec::new();
        loop {
            if let Err(error) = unsafe {
                GetFileInformationByHandleEx(
                    listing.0,
                    class,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * 8) as u32,
                )
            } {
                // ERROR_NO_MORE_FILES, or ERROR_FILE_NOT_FOUND for no entry at all.
                return match win(error) {
                    2 | 18 => Ok(names),
                    code => Err(code),
                };
            }
            class = FileFullDirectoryInfo;
            let mut entry = buffer.as_ptr().cast::<u8>();
            loop {
                // SAFETY: the file system fills the buffer with whole entries,
                // each aligned and linked to the next by its offset.
                let (next, name) = unsafe {
                    let info = entry.cast::<FILE_FULL_DIR_INFO>();
                    let name = std::slice::from_raw_parts(
                        (&raw const (*info).FileName).cast::<u16>(),
                        (*info).FileNameLength as usize / 2,
                    );
                    ((*info).NextEntryOffset as usize, name)
                };
                if let Ok(name) = String::from_utf16(name)
                    && name != "."
                    && name != ".."
                    && wanted(&name)
                {
                    names.push(name);
                }
                if next == 0 {
                    break;
                }
                entry = unsafe { entry.add(next) };
            }
        }
    }

    fn open_for_removal(&self, name: &str) -> Result<Option<Handle>> {
        // Like DeleteFile, removes a leaf link itself. Never open or truncate
        // its target, and never recurse into a directory with a matching
        // filename.
        match open_in(
            self.folder()?,
            Self::leaf(name)?,
            DELETE,
            SHARE_ALL,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT,
        ) {
            Ok(file) => Ok(Some(file)),
            Err(2 | 3) => Ok(None),
            Err(code) => Err(code),
        }
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<()> {
        if let Some(file) = self.open_for_removal(name)? {
            delete(&file, true)?;
        }
        Ok(())
    }

    /// A sharing violation on any old installation file must leave all of
    /// them available if the user cancels. Keep delete access until removal.
    pub(crate) fn remove_install_files<'a>(
        &self,
        names: &[&'a str],
    ) -> std::result::Result<(), (&'a str, u32)> {
        let mut files = Vec::with_capacity(names.len());
        for &name in names {
            if let Some(file) = self.open_for_removal(name).map_err(|code| (name, code))? {
                files.push((name, file));
            }
        }
        for (name, file) in files {
            delete(&file, true).map_err(|code| (name, code))?;
        }
        Ok(())
    }

    /// Takes part in a management lock that other helpers hold as an
    /// unshared open of the same file: fails with ERROR_SHARING_VIOLATION
    /// (32) while one of them holds it, and keeps them out while held. The
    /// leaf is opened itself, never followed. A directory is refused; an
    /// opened file that the check finds to be a link (a reparse point or one
    /// of several hard links) is refused with UNSAFE_PATH. An absent lock is
    /// `None`, or with `create` a new plain file in this pinned directory.
    pub(crate) fn lock(&self, name: &str, create: bool) -> Result<Option<Handle>> {
        let handle = match open_in(
            self.folder()?,
            Self::leaf(name)?,
            // Data access takes part in share-mode checks; nothing is written.
            FILE_READ_DATA | FILE_READ_ATTRIBUTES,
            FILE_SHARE_NONE,
            if create { FILE_OPEN_IF } else { FILE_OPEN },
            FILE_NON_DIRECTORY_FILE,
        ) {
            Ok(handle) => handle,
            Err(2) if !create => return Ok(None),
            Err(code) => return Err(code),
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(handle.0, &mut info) }.map_err(win)?;
        let link = FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DIRECTORY.0;
        if info.dwFileAttributes & link != 0 || info.nNumberOfLinks != 1 {
            return Err(UNSAFE_PATH);
        }
        Ok(Some(handle))
    }

    pub(crate) fn remove_empty(mut self) -> Result<()> {
        // Its own pin would refuse the deletion. All ancestors remain pinned
        // until this call finishes, and the directory is looked up in its
        // parent: a junction put in its place is removed itself.
        self.pins.pop();
        let folder = match open_in(
            self.folder()?,
            self.path.file_name().ok_or(87u32)?,
            DELETE,
            SHARE_ALL,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT,
        ) {
            Ok(folder) => folder,
            Err(2 | 3) => return Ok(()),
            Err(code) => return Err(code),
        };
        match delete(&folder, false) {
            // ERROR_DIR_NOT_EMPTY: what is left in it keeps it.
            Err(145) => Ok(()),
            result => result,
        }
    }
}

/// Opens `name` in the directory `parent` pins: looked up there, not along a
/// path, and a reparse point opened itself, never followed. An empty name
/// opens that directory anew. Once the directory itself has become a reparse
/// point, no name is looked up in it; the status NTFS gives for that,
/// STATUS_REPARSE_POINT_NOT_RESOLVED, becomes UNSAFE_PATH.
fn open_in(
    parent: &Handle,
    name: &OsStr,
    access: FILE_ACCESS_RIGHTS,
    share: FILE_SHARE_MODE,
    disposition: NTCREATEFILE_CREATE_DISPOSITION,
    options: NTCREATEFILE_CREATE_OPTIONS,
) -> Result<Handle> {
    let mut wide_name: Vec<u16> = name.encode_wide().collect();
    // ERROR_FILENAME_EXCED_RANGE
    let length = u16::try_from(wide_name.len() * 2).map_err(|_| 206u32)?;
    let object_name = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: PWSTR(wide_name.as_mut_ptr()),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.0,
        ObjectName: &object_name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = HANDLE::default();
    let mut io_status = IO_STATUS_BLOCK::default();
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut io_status,
            None,
            FILE_ATTRIBUTE_NORMAL,
            share,
            disposition,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            None,
            0,
        )
    };
    match status.0 as u32 {
        // STATUS_REPARSE_POINT_NOT_RESOLVED
        0xc000_0280 => Err(UNSAFE_PATH),
        _ if status.is_err() => Err(unsafe { RtlNtStatusToDosError(status) }),
        _ => Ok(Handle(handle)),
    }
}

/// Deletes what `handle` was opened on, as `fs::remove_file` and
/// RemoveDirectory do: its name goes at once where the volume supports that,
/// otherwise once the last handle to it closes. A read-only `file` goes too
/// where the volume can ignore the attribute; a read-only directory stays.
fn delete(handle: &Handle, file: bool) -> Result<()> {
    let mut flags = FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0;
    if file {
        flags |= FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0;
    }
    let posix = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags),
    };
    let at_once = unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfoEx,
            (&raw const posix).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    match at_once.map_err(win) {
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_INVALID_PARAMETER:
        // a volume or Windows version without the class or one of the flags.
        Err(1 | 50 | 87) => {}
        result => return result,
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(win)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Directory, Result};
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;
    use std::time::{Duration, Instant};
    use windows::Win32::Storage::FileSystem::{FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS};

    /// `opened`, tried again while a folder above `path` is open for writing.
    /// Tests work below the shared %TEMP%, which any program renaming an entry
    /// there holds that way for a moment. `path` itself is held only by the
    /// test that opens it, which expects the refusal.
    pub(super) fn past_other_programs(
        mut opened: Result<Option<Directory>>,
        path: &Path,
    ) -> Result<Option<Directory>> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut only_itself = 0;
        while matches!(opened, Err(32)) && only_itself < 20 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            let above = path.parent().map(Directory::pin);
            only_itself = if matches!(above, Some(Err(32))) {
                0
            } else {
                only_itself + 1
            };
            drop(above);
            opened = Directory::pin(path);
        }
        opened
    }

    #[test]
    fn a_folder_renamed_beside_a_pinned_one_only_delays_the_tests() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        let dir = root.join("runtime");
        fs::create_dir_all(&dir).unwrap();
        // As a rename opens the folder of its target: to add an entry.
        let writing = |folder: &Path| {
            fs::OpenOptions::new()
                .access_mode(FILE_ADD_FILE.0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
                .open(folder)
                .unwrap()
        };
        let held = writing(&root);
        assert!(matches!(Directory::pin(&dir), Err(32)));
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
        });
        assert!(Directory::open(&dir).unwrap().is_some());
        release.join().unwrap();
        // The folder itself is held for good: refused.
        let held = writing(&dir);
        assert!(matches!(Directory::open(&dir), Err(32)));
        drop(held);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn user_owned_directory_can_be_cleaned_without_trusting_or_rewriting_it() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        let dir = root.join("runtime");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&dir).unwrap();
        let source = root.join("unrelated.txt");
        fs::write(&source, b"unchanged").unwrap();
        fs::hard_link(&source, dir.join("grant.json")).unwrap();
        fs::write(dir.join("keep.txt"), b"unrelated").unwrap();
        let install_dir = crate::layout::root().unwrap();
        assert!(crate::security::protect_directory(&dir, &install_dir).is_err());
        let pinned = Directory::open(&dir).unwrap().unwrap();
        assert!(fs::rename(&root, root.with_extension("moved")).is_err());
        // The pin denies opening it for writing; it cannot deny the
        // FILE_WRITE_ATTRIBUTES that making it a junction takes (see
        // `a_pinned_directory_turned_into_a_junction_is_never_followed`).
        let writer = fs::OpenOptions::new()
            .access_mode(0x4000_0000)
            .custom_flags(0x0200_0000)
            .open(&dir);
        assert!(writer.is_err());
        assert_eq!(pinned.remove_file("../unrelated.txt"), Err(87));
        pinned.remove_file("grant.json").unwrap();
        pinned.remove_file("grant.json").unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"unchanged");
        pinned.remove_empty().unwrap();
        assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"unrelated");
        fs::remove_file(dir.join("keep.txt")).unwrap();
        Directory::open(&dir)
            .unwrap()
            .unwrap()
            .remove_empty()
            .unwrap();
        assert!(Directory::open(&dir).unwrap().is_none());
        fs::remove_file(source).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn a_read_only_file_goes_as_fs_remove_file_deletes_one() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        let dir = root.join("runtime");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&dir).unwrap();
        let file = dir.join("grant.json");
        fs::write(&file, b"retired").unwrap();
        let read_only = |path: &Path, value: bool| {
            let mut permissions = fs::metadata(path).unwrap().permissions();
            permissions.set_readonly(value);
            fs::set_permissions(path, permissions).unwrap();
        };
        // As a backup and restore tool may leave a retired record.
        read_only(&file, true);
        read_only(&dir, true);
        let pinned = Directory::open(&dir).unwrap().unwrap();
        let removed = pinned.remove_file("grant.json");
        let left = file.exists();
        if left {
            read_only(&file, false);
            fs::remove_file(&file).unwrap();
        }
        let emptied = pinned.remove_empty();
        if dir.exists() {
            read_only(&dir, false);
            fs::remove_dir(&dir).unwrap();
        }
        fs::remove_dir(&root).unwrap();
        assert_eq!((removed, left), (Ok(()), false));
        // A read-only folder stays, as RemoveDirectory leaves one.
        assert_eq!(emptied, Err(5));
    }

    /// Makes the empty folder `path` a junction to `target`. A mount-point
    /// junction needs no symbolic-link privilege, and setting it takes only
    /// FILE_WRITE_ATTRIBUTES, which no sharing mode denies: the folder's
    /// owner can do it while Argus holds the folder open.
    pub(crate) fn junction(path: &Path, target: &Path) {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;

        let substitute: Vec<u16> = format!(r"\??\{}", target.display())
            .encode_utf16()
            .collect();
        let length = (substitute.len() * 2) as u16;
        let mut data = 0xa000_0003u32.to_le_bytes().to_vec();
        for value in [length + 12, 0, 0, length, length + 2, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in substitute.into_iter().chain([0, 0]) {
            data.extend_from_slice(&value.to_le_bytes());
        }
        let file = fs::OpenOptions::new()
            .access_mode(0x100)
            .custom_flags(0x0220_0000)
            .open(path)
            .unwrap();
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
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

    #[test]
    fn directory_junctions_are_rejected_at_the_leaf_and_in_ancestors() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        fs::create_dir(&root).unwrap();
        let target = root.join("target");
        let junction = root.join("junction");
        fs::create_dir(&target).unwrap();
        fs::create_dir(&junction).unwrap();
        fs::write(target.join("grant.json"), b"keep").unwrap();
        self::junction(&junction, &target);
        assert!(matches!(
            Directory::open(&junction),
            Err(crate::util::UNSAFE_PATH)
        ));
        assert!(matches!(
            Directory::open(&junction.join("child")),
            Err(crate::util::UNSAFE_PATH)
        ));
        assert_eq!(fs::read(target.join("grant.json")).unwrap(), b"keep");
        fs::remove_dir(junction).unwrap();
        fs::remove_file(target.join("grant.json")).unwrap();
        fs::remove_dir(target).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn a_pinned_directory_turned_into_a_junction_is_never_followed() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        let dir = root.join("runtime");
        let other = root.join("other");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(dir.join("grant.json"), b"planted").unwrap();
        for name in ["grant.json", "install.lock"] {
            fs::write(other.join(name), b"keep").unwrap();
        }
        let pinned = Directory::open(&dir).unwrap().unwrap();
        let wanted = |name: &str| name == "grant.json";
        assert_eq!(pinned.names(wanted).unwrap(), ["grant.json"]);
        // Its owner empties the folder and makes it a junction to another
        // folder that holds the same names.
        fs::remove_file(dir.join("grant.json")).unwrap();
        junction(&dir, &other);
        let removed = pinned.remove_file("grant.json");
        assert_eq!(fs::read(other.join("grant.json")).unwrap(), b"keep");
        // Nothing is looked up through the link; it is refused as one.
        assert_eq!(removed, Err(crate::util::UNSAFE_PATH));
        for create in [false, true] {
            let held = pinned.lock("install.lock", create);
            // Not the other folder's lock, which an unshared open would hold.
            assert_eq!(fs::read(other.join("install.lock")).unwrap(), b"keep");
            assert!(matches!(held, Err(crate::util::UNSAFE_PATH)));
        }
        assert_eq!(pinned.names(wanted).unwrap(), Vec::<String>::new());
        // The junction itself goes; what it points to stays.
        pinned.remove_empty().unwrap();
        assert!(fs::symlink_metadata(&dir).is_err());
        for name in ["grant.json", "install.lock"] {
            assert_eq!(fs::read(other.join(name)).unwrap(), b"keep");
            fs::remove_file(other.join(name)).unwrap();
        }
        fs::remove_dir(other).unwrap();
        fs::remove_dir(root).unwrap();
    }

    /// Makes `path` a file reparse point: a symbolic link to `target` where
    /// the account may create one, otherwise a third-party tag that no filter
    /// handles, which only an open of the point itself gets past.
    pub(crate) fn reparse_file(path: &Path, target: &Path) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;

        if std::os::windows::fs::symlink_file(target, path).is_ok() {
            return Ok(());
        }
        fs::write(path, b"")?;
        let file = fs::OpenOptions::new()
            .access_mode(0x4000_0000)
            .custom_flags(0x0020_0000)
            .open(path)?;
        // REPARSE_GUID_DATA_BUFFER: tag, data length, reserved, GUID, data.
        let mut data = 0x0000_1234u32.to_le_bytes().to_vec();
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&[0x41; 16]);
        data.extend_from_slice(b"test");
        let mut returned = 0;
        let set = unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
                0x0009_00a4,
                Some(data.as_ptr().cast()),
                data.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        };
        drop(file);
        if let Err(error) = set {
            fs::remove_file(path)?;
            return Err(std::io::Error::from_raw_os_error(
                crate::util::win(error) as i32
            ));
        }
        Ok(())
    }

    #[test]
    fn locks_open_only_the_named_plain_file_and_never_its_target() {
        let root =
            std::env::temp_dir().join(format!("argus-cleanup-{}", crate::taskmgr::id().unwrap()));
        fs::create_dir(&root).unwrap();
        // Links are made before the pin, which denies the target-directory
        // write access that creating a hard link needs.
        let outside = root.with_extension("outside");
        fs::write(&outside, b"unchanged").unwrap();
        fs::hard_link(&outside, root.join("linked.lock")).unwrap();
        let target = root.with_extension("target");
        let reparse = reparse_file(&root.join("reparse.lock"), &target);
        let pinned = Directory::open(&root).unwrap().unwrap();
        let path = root.join("install.lock");
        assert!(pinned.lock("install.lock", false).unwrap().is_none());
        assert!(!path.exists());

        // The management helpers' own open: write, create, no sharing.
        let helper = || {
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .open(&path)
        };
        let held = pinned.lock("install.lock", true).unwrap().unwrap();
        assert_eq!(helper().unwrap_err().raw_os_error(), Some(32));
        assert!(matches!(pinned.lock("install.lock", false), Err(32)));
        drop(held);
        let other = helper().unwrap();
        assert!(matches!(pinned.lock("install.lock", false), Err(32)));
        assert!(matches!(pinned.lock("install.lock", true), Err(32)));
        drop(other);
        assert!(pinned.lock("install.lock", false).unwrap().is_some());

        for create in [false, true] {
            assert!(matches!(
                pinned.lock("linked.lock", create),
                Err(crate::util::UNSAFE_PATH)
            ));
        }
        assert_eq!(fs::read(&outside).unwrap(), b"unchanged");

        match reparse {
            Ok(()) => {
                for create in [false, true] {
                    assert!(matches!(
                        pinned.lock("reparse.lock", create),
                        Err(crate::util::UNSAFE_PATH)
                    ));
                }
                assert!(!target.exists());
                pinned.remove_file("reparse.lock").unwrap();
            }
            Err(error) => eprintln!("no file reparse point for this account: {error}"),
        }
        assert!(matches!(pinned.lock("..\\install.lock", true), Err(87)));

        for name in ["install.lock", "linked.lock"] {
            pinned.remove_file(name).unwrap();
        }
        pinned.remove_empty().unwrap();
        fs::remove_file(outside).unwrap();
    }
}
