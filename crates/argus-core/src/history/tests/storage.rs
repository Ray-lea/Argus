//! A history folder the records cannot reach or leave (GitHub issue 327):
//! the failure the interface is told, the copies a move leaves behind, and
//! the check of a folder an elevated run picks.
use super::*;

#[test]
fn write_failures_are_told_by_their_cause() {
    let kind = |code| WriteFailure::of(&io::Error::from_raw_os_error(code));
    // Access denied, a write-protected medium, a full disk.
    assert_eq!(kind(5), WriteFailure::Denied);
    assert_eq!(kind(19), WriteFailure::Denied);
    assert_eq!(kind(112), WriteFailure::Full);
    assert_eq!(kind(39), WriteFailure::Full);
    assert_eq!(kind(32), WriteFailure::Other);
    assert_eq!(
        WriteFailure::of(&io::ErrorKind::PermissionDenied.into()),
        WriteFailure::Denied
    );
}

#[test]
fn a_recorder_tells_failures_from_the_second_in_a_row_until_it_writes() {
    let dir = temp_dir("write-failure");
    let denied = io::Error::from_raw_os_error(5);
    let mut rec = HistoryRecorder::new(dir.clone());
    let before = write_failures_begun();
    // One failure may be a brief lock: the retry comes five seconds later.
    rec.note_io_failure(&denied);
    assert_eq!(write_failure(&dir), None);
    rec.note_io_failure(&denied);
    assert_eq!(write_failure(&dir), Some(WriteFailure::Denied));
    let begun = write_failures_begun();
    assert!(begun > before);
    // Failing on tells nothing new; a change of cause only changes the kind.
    // Other tests' recorders move the counts too, so only growth is checked.
    let changed = write_failures_changed();
    rec.note_io_failure(&io::Error::from_raw_os_error(112));
    assert_eq!(write_failure(&dir), Some(WriteFailure::Full));
    assert!(write_failures_changed() > changed);
    let changed = write_failures_changed();
    rec.note_io_success();
    assert_eq!(write_failure(&dir), None);
    assert!(write_failures_changed() > changed);
    // Failing again after a write is told again.
    rec.note_io_failure(&denied);
    rec.note_io_failure(&denied);
    assert!(write_failures_begun() > begun);
    assert_eq!(write_failure(&dir), Some(WriteFailure::Denied));
    // A failure goes with its recorder.
    drop(rec);
    assert_eq!(write_failure(&dir), None);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn a_move_counts_the_records_the_folder_given_up_keeps() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let old = temp_dir("left-behind-old");
    let new = temp_dir("left-behind-new");
    let files = ["2026-01-01.hist", "2026-01-01.idx", "2026-01-02.hist"];
    for name in files {
        fs::write(old.join(name), name).unwrap();
    }
    // Readable, so it is copied, but not deletable while this is open: as a
    // folder this run may read and not change.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(old.join(files[0]))
        .unwrap();
    let moved = move_records(&old, &new, || Ok(())).unwrap();
    assert_eq!(moved.left_behind, 1);
    for name in files {
        assert_eq!(fs::read(new.join(name)).unwrap(), name.as_bytes());
    }
    assert!(old.join(files[0]).exists());
    assert!(!old.join(files[1]).exists());
    drop(held);
    // Nothing held: nothing left.
    let back = move_records(&new, &old, || Ok(()));
    assert!(back.is_err(), "the copy left behind is in the way");
    fs::remove_file(old.join(files[0])).unwrap();
    assert_eq!(move_records(&new, &old, || Ok(())).unwrap().left_behind, 0);
    fs::remove_dir_all(old).unwrap();
    fs::remove_dir_all(new).unwrap();
}

#[test]
fn removing_a_history_folder_keeps_what_argus_did_not_write() {
    let dir = temp_dir("remove-own");
    let records = [
        "2026-01-01.hist",
        "2026-01-01.idx",
        "2026-01-01.proc",
        "2026-01-01.tail",
        super::super::watch::FILE_NAME,
    ];
    for name in records {
        fs::write(dir.join(name), name).unwrap();
    }
    // The user's own, in a folder they chose.
    fs::write(dir.join("notes.txt"), b"keep").unwrap();
    fs::create_dir(dir.join("photos")).unwrap();
    remove_directory(&dir).unwrap();
    let mut left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["notes.txt", "photos"]);
    // No longer marked: a second pass touches nothing.
    remove_directory(&dir).unwrap();
    assert!(dir.join("notes.txt").exists());
    fs::remove_dir_all(&dir).unwrap();
    // Missing already: nothing to do.
    remove_directory(&dir).unwrap();

    // A folder Argus alone wrote to goes with its records.
    let own = temp_dir("remove-empty");
    fs::write(own.join("2026-01-02.hist"), b"x").unwrap();
    remove_directory(&own).unwrap();
    assert!(!own.exists());
}

#[test]
fn a_folder_refused_to_standard_rights_is_told_apart() {
    let refused = io::Error::new(io::ErrorKind::PermissionDenied, StandardRightsDenied);
    assert!(denied_to_standard_rights(&refused));
    assert!(!denied_to_standard_rights(&io::Error::from_raw_os_error(5)));
}

#[cfg(windows)]
mod tokens {
    use super::*;
    use crate::util::OwnedHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        DuplicateToken, GetTokenInformation, SecurityIdentification, TOKEN_DUPLICATE,
        TOKEN_LINKED_TOKEN, TOKEN_QUERY, TokenLinkedToken,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn own_token() -> OwnedHandle {
        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY,
                &mut token,
            )
        }
        .unwrap();
        OwnedHandle(token)
    }

    /// This process's own token as the check gets the standard one: at the
    /// identification level.
    fn identification() -> OwnedHandle {
        let own = own_token();
        let mut token = HANDLE::default();
        unsafe { DuplicateToken(own.0, SecurityIdentification, &mut token) }.unwrap();
        OwnedHandle(token)
    }

    /// The other half of a split token, as `TokenLinkedToken` gives it
    /// without `SeTcbPrivilege`: the elevated token, run without elevation.
    fn linked() -> Option<OwnedHandle> {
        let own = own_token();
        let mut linked = TOKEN_LINKED_TOKEN::default();
        let mut len = 0;
        unsafe {
            GetTokenInformation(
                own.0,
                TokenLinkedToken,
                Some((&mut linked as *mut TOKEN_LINKED_TOKEN).cast()),
                size_of::<TOKEN_LINKED_TOKEN>() as u32,
                &mut len,
            )
        }
        .ok()?;
        Some(OwnedHandle(linked.LinkedToken))
    }

    #[test]
    fn a_token_that_made_the_folder_may_keep_records_there() {
        let dir = temp_dir("standard-rights");
        let probe = dir.join(".probe");
        let file = std::fs::File::create_new(&probe).unwrap();
        let token = identification();
        assert!(standard_access::imp::allowed(&dir, &file, token.0).unwrap());
        drop(file);
        fs::remove_file(probe).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Program Files takes new folders from administrators only. Run without
    /// elevation, this process stands in for Argus with standard rights, and
    /// its linked token, at the identification level as an elevated run gets
    /// the standard one, for the other side of the split.
    #[test]
    fn standard_rights_cannot_add_records_under_program_files() {
        if crate::privilege::is_elevated() {
            return;
        }
        let Some(folder) = std::env::var_os("ProgramFiles").map(PathBuf::from) else {
            return;
        };
        let token = identification();
        assert!(!standard_access::imp::folder_allowed(&folder, token.0).unwrap());
        match linked() {
            Some(elevated) => {
                assert!(standard_access::imp::folder_allowed(&folder, elevated.0).unwrap());
            }
            None => eprintln!("No linked token for this account"),
        }
    }
}
