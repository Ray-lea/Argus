//! The folder plugins are kept in, below Argus's own data folder.
//!
//! Argus may run as administrator while anything the user runs can change
//! that folder. The data folder may itself be a link, as the rest of Argus
//! accepts, but nothing in it is ever found by a path resolved again:
//! each folder is opened in the one before it, a link (a junction, a
//! symbolic link) is refused where it stands, and files are listed, opened,
//! written and deleted in the folder held open, by names of Argus's making.
//! What a link in it points at is never listed, read, written or deleted.
//!
//! `argus_service`'s `cleanup::Directory` works the same way for folders to
//! be emptied and is kept to deletion; this one is for reading and writing
//! files that are checked whenever they are read.
use std::io;
use std::path::Path;
use std::time::SystemTime;

/// `name` as one plain file name. The callers make these themselves; this
/// keeps a mistake there from becoming a path.
fn plain(name: &str) -> io::Result<&str> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    ok.then_some(name)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
}

/// What a folder says of a file in it, without opening the file.
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) modified: SystemTime,
}

/// A link stands where a folder or file of Argus's should.
pub(super) fn is_link_error(error: &io::Error) -> bool {
    error.raw_os_error() == Some(LINKED)
}

/// ERROR_STOPPED_ON_SYMLINK
const LINKED: i32 = 681;

fn linked() -> io::Error {
    io::Error::from_raw_os_error(LINKED)
}

#[cfg(windows)]
mod imp {
    use super::{Entry, linked, plain};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use std::time::{Duration, SystemTime};
    use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows::Wdk::Storage::FileSystem::{
        FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_IF,
        FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
        FileRenameInformation, NTCREATEFILE_CREATE_DISPOSITION, NTCREATEFILE_CREATE_OPTIONS,
        NtCreateFile, NtSetInformationFile,
    };
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, HANDLE, NTSTATUS, OBJ_CASE_INSENSITIVE,
        RtlNtStatusToDosError, UNICODE_STRING,
    };
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_ACCESS_RIGHTS, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_MODE, FILE_SHARE_NONE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        FileDispositionInfo, FileFullDirectoryInfo, FileFullDirectoryRestartInfo,
        GetFileInformationByHandleEx, SYNCHRONIZE, SetFileInformationByHandle,
    };
    use windows::Win32::System::IO::IO_STATUS_BLOCK;
    use windows::core::PWSTR;

    pub(crate) struct Folder {
        /// `base` and `below` in order. Open without delete sharing, so none of them is
        /// renamed or replaced meanwhile.
        folders: Vec<File>,
    }

    fn failed(status: NTSTATUS) -> io::Error {
        // STATUS_REPARSE_POINT_NOT_RESOLVED: the folder became a link after
        // it was opened.
        if status.0 as u32 == 0xc000_0280 {
            return linked();
        }
        io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32)
    }

    /// Opens `name` in `parent`: a link is opened itself, never followed.
    fn open_in(
        parent: &File,
        name: &str,
        access: FILE_ACCESS_RIGHTS,
        share: FILE_SHARE_MODE,
        disposition: NTCREATEFILE_CREATE_DISPOSITION,
        options: NTCREATEFILE_CREATE_OPTIONS,
    ) -> io::Result<File> {
        let mut wide: Vec<u16> = plain(name)?.encode_utf16().collect();
        // `plain` keeps it far below the 32,767 units a name can have.
        let length = (wide.len() * 2) as u16;
        let object_name = UNICODE_STRING {
            Length: length,
            MaximumLength: length,
            Buffer: PWSTR(wide.as_mut_ptr()),
        };
        let attributes = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: HANDLE(parent.as_raw_handle()),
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
        if status.is_err() {
            return Err(failed(status));
        }
        Ok(unsafe { File::from_raw_handle(handle.0) })
    }

    fn not_linked(file: File) -> io::Result<File> {
        if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(linked());
        }
        Ok(file)
    }

    impl Folder {
        /// `base` followed by the folders `below`. `base` itself, Argus's
        /// local data folder, is opened as Windows leads to it: moving that
        /// folder to another drive leaves a link. None where a folder is
        /// missing, unless they are to be made.
        pub(crate) fn open(base: &Path, below: &[&str], create: bool) -> io::Result<Option<Self>> {
            let missing = |error: &io::Error| !create && error.kind() == io::ErrorKind::NotFound;
            let opened = std::fs::OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY.0 | FILE_TRAVERSE.0 | FILE_READ_ATTRIBUTES.0)
                .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
                .open(base);
            let mut folders = vec![match opened {
                Err(error) if missing(&error) => return Ok(None),
                opened => opened?,
            }];
            for name in below {
                let opened = open_in(
                    &folders[folders.len() - 1],
                    name,
                    FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    if create { FILE_OPEN_IF } else { FILE_OPEN },
                    FILE_DIRECTORY_FILE,
                );
                folders.push(match opened {
                    Err(error) if missing(&error) => return Ok(None),
                    opened => not_linked(opened?)?,
                });
            }
            Ok(Some(Self { folders }))
        }

        fn folder(&self) -> &File {
            // `open` puts `base` there before anything else.
            &self.folders[self.folders.len() - 1]
        }

        /// What is in the folder. Asked of the folder held open: an empty
        /// one can be made a link under an open handle, and its path would
        /// then lead to what is in another.
        pub(crate) fn entries(&self) -> io::Result<Vec<Entry>> {
            let mut buffer = vec![0u64; 2 * 1024];
            let mut class = FileFullDirectoryRestartInfo;
            let mut entries = Vec::new();
            loop {
                let filled = unsafe {
                    GetFileInformationByHandleEx(
                        HANDLE(self.folder().as_raw_handle()),
                        class,
                        buffer.as_mut_ptr().cast(),
                        (buffer.len() * 8) as u32,
                    )
                };
                if let Err(error) = filled {
                    let done = [ERROR_NO_MORE_FILES, ERROR_FILE_NOT_FOUND]
                        .iter()
                        .any(|code| error.code() == code.to_hresult());
                    return if done { Ok(entries) } else { Err(error.into()) };
                }
                class = FileFullDirectoryInfo;
                let mut entry = buffer.as_ptr().cast::<u8>();
                loop {
                    // SAFETY: the file system fills the buffer with whole
                    // entries, each aligned and linked to the next by its
                    // offset.
                    let (next, name, modified) = unsafe {
                        let info = entry.cast::<FILE_FULL_DIR_INFO>();
                        let name = std::slice::from_raw_parts(
                            (&raw const (*info).FileName).cast::<u16>(),
                            (*info).FileNameLength as usize / 2,
                        );
                        let next = (*info).NextEntryOffset as usize;
                        (next, String::from_utf16(name), (*info).LastWriteTime)
                    };
                    if let Ok(name) = name
                        && name != "."
                        && name != ".."
                    {
                        entries.push(Entry {
                            name,
                            modified: system_time(modified),
                        });
                    }
                    if next == 0 {
                        break;
                    }
                    entry = unsafe { entry.add(next) };
                }
            }
        }

        /// The first `limit` bytes of a file, None where there is none.
        pub(crate) fn read(&self, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
            let opened = open_in(
                self.folder(),
                name,
                FILE_GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE,
            );
            let file = match opened {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                opened => not_linked(opened?)?,
            };
            let mut bytes = Vec::new();
            file.take(limit).read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }

        /// Puts a file in place of the one called `name`, if there is one,
        /// at once and whole. A link of that name is replaced, not followed.
        pub(crate) fn write(&self, name: &str, partial: &str, bytes: &[u8]) -> io::Result<()> {
            let mut file = open_in(
                self.folder(),
                partial,
                FILE_GENERIC_WRITE | DELETE,
                FILE_SHARE_NONE,
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE,
            )?;
            let written = file
                .write_all(bytes)
                .and_then(|()| file.sync_all())
                .and_then(|()| rename(&file, plain(name)?));
            if written.is_err() {
                // Left for `sweep` where this fails as well.
                let _ = delete(&file);
            }
            written
        }

        /// Deletes one file by its name; a link of that name goes itself.
        pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
            let opened = open_in(
                self.folder(),
                name,
                DELETE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE,
            );
            match opened {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                opened => delete(&opened?),
            }
        }
    }

    /// A file system's time: 100 ns units since 1601.
    fn system_time(units: i64) -> SystemTime {
        const TO_1970: u64 = 11_644_473_600;
        let units = units.max(0) as u64;
        let since_1601 = Duration::new(units / 10_000_000, (units % 10_000_000) as u32 * 100);
        SystemTime::UNIX_EPOCH + since_1601.saturating_sub(Duration::from_secs(TO_1970))
    }

    /// Renames an open file within its folder: a name alone, with no folder
    /// given, stays in the one the file is in.
    fn rename(file: &File, name: &str) -> io::Result<()> {
        let wide: Vec<u16> = name.encode_utf16().collect();
        let head = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
        let size = (head + wide.len() * 2).max(size_of::<FILE_RENAME_INFORMATION>());
        // Eight-byte units, for the alignment of the handle in it.
        let mut buffer = vec![0u64; size.div_ceil(8)];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        let mut io_status = IO_STATUS_BLOCK::default();
        let status = unsafe {
            (*info).Anonymous.ReplaceIfExists = 1;
            (*info).FileNameLength = (wide.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(
                wide.as_ptr(),
                info.cast::<u8>().add(head).cast::<u16>(),
                wide.len(),
            );
            NtSetInformationFile(
                HANDLE(file.as_raw_handle()),
                &mut io_status,
                info.cast(),
                size as u32,
                FileRenameInformation,
            )
        };
        if status.is_err() {
            return Err(failed(status));
        }
        Ok(())
    }

    fn delete(file: &File) -> io::Result<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&raw const disposition).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(io::Error::from)
    }
}

/// Without Windows's handles: the same steps by path. Argus does not run
/// elevated there.
#[cfg(not(windows))]
mod imp {
    use super::{Entry, linked, plain};
    use std::fs;
    use std::io::{self, Read, Write};
    use std::path::{Path, PathBuf};

    pub(crate) struct Folder(PathBuf);

    fn not_linked(path: &Path) -> io::Result<()> {
        if fs::symlink_metadata(path)?.is_symlink() {
            return Err(linked());
        }
        Ok(())
    }

    impl Folder {
        pub(crate) fn open(base: &Path, below: &[&str], create: bool) -> io::Result<Option<Self>> {
            let mut path = base.to_owned();
            for name in below {
                path.push(plain(name)?);
                match not_linked(&path) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        if !create {
                            return Ok(None);
                        }
                        fs::create_dir(&path)?;
                    }
                    found => found?,
                }
            }
            Ok(Some(Self(path)))
        }

        pub(crate) fn entries(&self) -> io::Result<Vec<Entry>> {
            Ok(fs::read_dir(&self.0)?
                .flatten()
                .filter_map(|entry| {
                    // Of the entry itself, not of what a link leads to.
                    let modified = entry.metadata().ok()?.modified().ok()?;
                    let name = entry.file_name().into_string().ok()?;
                    Some(Entry { name, modified })
                })
                .collect())
        }

        pub(crate) fn read(&self, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
            let path = self.0.join(plain(name)?);
            match not_linked(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                found => found?,
            }
            let mut bytes = Vec::new();
            fs::File::open(path)?.take(limit).read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }

        pub(crate) fn write(&self, name: &str, partial: &str, bytes: &[u8]) -> io::Result<()> {
            let partial = self.0.join(plain(partial)?);
            let mut file = fs::File::create_new(&partial)?;
            let written = file
                .write_all(bytes)
                .and_then(|()| file.sync_all())
                .and_then(|()| fs::rename(&partial, self.0.join(plain(name)?)));
            if written.is_err() {
                let _ = fs::remove_file(&partial);
            }
            written
        }

        pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
            match fs::remove_file(self.0.join(plain(name)?)) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                removed => removed,
            }
        }
    }
}

pub(super) use imp::Folder;

/// Reads the start of a file the user chose: opened once, for reading.
pub(super) fn read_chosen(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(all(test, windows))]
pub(super) mod tests {
    use super::{Folder, is_link_error};
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    const BELOW: [&str; 2] = ["app", "plugins"];

    fn names(folder: &Folder) -> Vec<String> {
        let entries = folder.entries().unwrap().into_iter();
        entries.map(|entry| entry.name).collect()
    }

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("argus-plugin-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Makes `link` a junction to `target`, which takes no privilege.
    pub(crate) fn junction(link: &Path, target: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
    }

    /// Makes an empty folder that is there a junction to `target`.
    fn make_junction(folder: &Path, target: &Path) {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES,
        };
        use windows::Win32::System::IO::DeviceIoControl;
        use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
        use windows::Win32::System::SystemServices::IO_REPARSE_TAG_MOUNT_POINT;

        let real = format!("\\??\\{}", target.display());
        let real: Vec<u16> = real.encode_utf16().collect();
        // REPARSE_DATA_BUFFER: the real name, then an empty one to show, each
        // with a zero behind it.
        let bytes = real.len() * 2;
        let mut buffer = IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes().to_vec();
        for value in [8 + bytes + 4, 0, 0, bytes, bytes + 2, 0] {
            buffer.extend((value as u16).to_le_bytes());
        }
        buffer.extend(
            real.iter()
                .chain(&[0, 0])
                .flat_map(|unit| unit.to_le_bytes()),
        );
        let opened = fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(folder)
            .unwrap();
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(opened.as_raw_handle()),
                FSCTL_SET_REPARSE_POINT,
                Some(buffer.as_ptr().cast()),
                buffer.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .unwrap();
    }

    #[test]
    fn files_are_written_read_replaced_and_deleted() {
        let place = Place::new("files");
        assert!(Folder::open(&place.0, &BELOW, false).unwrap().is_none());
        assert!(!place.0.join("app").exists());
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        assert_eq!(folder.read("a.x", 10).unwrap(), None);
        folder.write("a.x", "a.x.1.tmp", b"first").unwrap();
        folder
            .write("a.x", "a.x.2.tmp", b"second and longer")
            .unwrap();
        assert_eq!(folder.read("a.x", 6).unwrap().unwrap(), b"second");
        assert_eq!(names(&folder), ["a.x"]);
        folder.remove("a.x").unwrap();
        folder.remove("a.x").unwrap();
        assert!(names(&folder).is_empty());
    }

    #[test]
    fn a_name_is_never_a_path() {
        let place = Place::new("names");
        fs::write(place.0.join("app.txt"), b"kept").unwrap();
        let folder = Folder::open(&place.0, &["app"], true).unwrap().unwrap();
        for name in [
            "",
            "..",
            "../app.txt",
            "..\\app.txt",
            "a\\b",
            "a/b",
            "a.x:s",
            "C:x",
            ".hidden",
            "a b",
        ] {
            assert!(folder.read(name, 1).is_err(), "{name}");
            assert!(folder.write(name, "a.tmp", b"x").is_err(), "{name}");
            assert!(folder.write("a.x", name, b"x").is_err(), "{name}");
            assert!(folder.remove(name).is_err(), "{name}");
        }
        assert!(names(&folder).is_empty());
        assert_eq!(fs::read(place.0.join("app.txt")).unwrap(), b"kept");
    }

    #[test]
    fn a_junction_at_any_level_is_refused() {
        for level in 0..BELOW.len() {
            let place = Place::new(&format!("junction-{level}"));
            let elsewhere = place.0.join("elsewhere");
            fs::create_dir(&elsewhere).unwrap();
            fs::write(elsewhere.join("a.x"), b"not ours").unwrap();
            let mut path = place.0.clone();
            for name in &BELOW[..level] {
                path.push(name);
                fs::create_dir(&path).unwrap();
            }
            junction(&path.join(BELOW[level]), &elsewhere);
            for create in [false, true] {
                let error = Folder::open(&place.0, &BELOW, create).err().unwrap();
                assert!(is_link_error(&error), "{level}: {error}");
            }
            let left: Vec<_> = fs::read_dir(&elsewhere).unwrap().flatten().collect();
            assert_eq!(left.len(), 1);
            fs::remove_dir(path.join(BELOW[level])).unwrap();
        }
    }

    #[test]
    fn a_junction_in_place_of_a_file_is_not_followed() {
        let place = Place::new("leaf");
        let elsewhere = place.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("kept"), b"kept").unwrap();
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        let link = place.0.join("app").join("plugins").join("a.x");
        junction(&link, &elsewhere);
        assert!(folder.read("a.x", 10).is_err());
        assert!(folder.remove("a.x").is_err());
        assert!(folder.write("a.x", "a.tmp", b"new").is_err());
        assert_eq!(fs::read(elsewhere.join("kept")).unwrap(), b"kept");
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
        // Nothing half-written stays behind.
        assert_eq!(names(&folder), ["a.x"]);
        fs::remove_dir(link).unwrap();
    }

    #[test]
    fn the_folders_cannot_be_swapped_while_they_are_open() {
        let place = Place::new("swap");
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        for path in [place.0.join("app"), place.0.join("app").join("plugins")] {
            assert!(fs::rename(&path, place.0.join("moved")).is_err());
        }
        folder.write("a.x", "a.tmp", b"x").unwrap();
        drop(folder);
        fs::rename(place.0.join("app"), place.0.join("moved")).unwrap();
    }

    /// An empty folder can be made a junction though it is held open.
    #[test]
    fn a_folder_made_a_link_while_open_is_not_followed() {
        let place = Place::new("converted");
        let elsewhere = place.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("a.x"), b"not ours").unwrap();
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        let path = place.0.join("app").join("plugins");
        make_junction(&path, &elsewhere);
        assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
        assert!(names(&folder).is_empty());
        assert!(is_link_error(&folder.read("a.x", 10).unwrap_err()));
        assert!(is_link_error(&folder.remove("a.x").unwrap_err()));
        let written = folder.write("b.x", "b.tmp", b"new");
        assert!(is_link_error(&written.unwrap_err()));
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
        assert_eq!(fs::read(elsewhere.join("a.x")).unwrap(), b"not ours");
        drop(folder);
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn entries_say_when_a_file_was_written() {
        let place = Place::new("entries");
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        // More than one buffer of them.
        let count = 300;
        for at in 0..count {
            // Not by `Folder::write`, which waits for the disk each time.
            let path = place.0.join("app").join("plugins");
            fs::write(path.join(format!("{at:0>40}.x")), b"x").unwrap();
        }
        let entries = folder.entries().unwrap();
        assert_eq!(entries.len(), count);
        for entry in &entries {
            let path = place.0.join("app").join("plugins").join(&entry.name);
            let modified = fs::metadata(path).unwrap().modified().unwrap();
            assert_eq!(entry.modified, modified);
        }
        // Asked again, from the first.
        assert_eq!(names(&folder).len(), count);
    }

    #[test]
    fn a_file_in_use_keeps_its_contents() {
        let place = Place::new("busy");
        let folder = Folder::open(&place.0, &BELOW, true).unwrap().unwrap();
        folder.write("a.x", "a.1.tmp", b"old").unwrap();
        let path = place.0.join("app").join("plugins").join("a.x");
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(folder.write("a.x", "a.2.tmp", b"new").is_err());
        assert!(folder.remove("a.x").is_err());
        assert_eq!(names(&folder), ["a.x"]);
        drop(held);
        assert_eq!(folder.read("a.x", 10).unwrap().unwrap(), b"old");
    }
}
