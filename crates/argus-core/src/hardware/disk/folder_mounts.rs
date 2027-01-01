//! Volumes mounted in a folder and without a drive letter.
//!
//! The mount manager names them without touching a disk, but asking one for
//! its extents opens it, which can block like a drive letter's probe. So they
//! are all read on one short-lived thread, and seldom: when Argus starts,
//! when a disk comes or goes, and every few minutes, since mounting a volume
//! in a folder sends no device notification.

use std::collections::HashMap;
use std::sync::{Arc, mpsc::Sender};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_MORE_DATA, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetVolumePathNamesForVolumeNameW,
};
use windows::core::PCWSTR;

use super::{access, volume_disks};
use crate::util::{from_wide, wide};

const REFRESH_AFTER: Duration = Duration::from_secs(300);
/// A disk arrives before its volumes are mounted.
const SETTLES_IN: Duration = Duration::from_secs(10);
/// Longest list of mount points read for one volume, in characters.
const MAX_PATHS: u32 = 64 * 1024;

/// Folders by the physical disk their volumes are on.
pub(super) type Folders = HashMap<u32, Vec<String>>;
pub(super) type FolderReader = Arc<dyn Fn() -> Folders + Send + Sync>;

pub(super) struct FolderMounts {
    read: FolderReader,
    reading: bool,
    due_at: Option<Instant>,
    folders: Folders,
}

impl FolderMounts {
    pub(super) fn new() -> Self {
        Self::with_reader(Arc::new(|| folders_of(native_mounts(), native_disks)))
    }

    pub(super) fn with_reader(read: FolderReader) -> Self {
        Self {
            read,
            reading: false,
            due_at: None,
            folders: Folders::new(),
        }
    }

    /// Starts a read when one is due. A read that hangs holds back later ones,
    /// not the caller.
    pub(super) fn sync<E: Send + 'static>(
        &mut self,
        now: Instant,
        pnp_changed: bool,
        sink: &Sender<E>,
        wrap: fn(Folders) -> E,
    ) {
        if pnp_changed {
            self.due_at = self.due_at.map(|due| due.min(now + SETTLES_IN));
        }
        if self.reading || self.due_at.is_some_and(|due| now < due) {
            return;
        }
        let (read, sink) = (self.read.clone(), sink.clone());
        self.reading = std::thread::Builder::new()
            .name("argus-vol-folders".into())
            .spawn(move || {
                let _ = sink.send(wrap(read()));
            })
            .is_ok();
        self.due_at = Some(now + REFRESH_AFTER);
    }

    pub(super) fn apply(&mut self, folders: Folders) {
        self.reading = false;
        self.folders = folders;
    }

    pub(super) fn on(&self, disk: u32) -> &[String] {
        self.folders.get(&disk).map_or(&[], Vec::as_slice)
    }
}

/// One folder for each volume without a drive letter, by disk. A volume with
/// a letter is listed under it already, and is not opened here.
fn folders_of(
    mounts: Vec<(String, Vec<String>)>,
    disks: impl Fn(&str) -> Option<Vec<u32>>,
) -> Folders {
    let mut folders = Folders::new();
    for (volume, paths) in mounts {
        let Some(folder) = only_in_folder(&paths) else {
            continue;
        };
        for disk in disks(&volume).unwrap_or_default() {
            folders.entry(disk).or_default().push(folder.to_owned());
        }
    }
    for list in folders.values_mut() {
        list.sort();
    }
    folders
}

fn only_in_folder(paths: &[String]) -> Option<&str> {
    let folder = |path: &String| path.trim_end_matches('\\').len() > 2;
    if !paths.iter().all(folder) {
        return None;
    }
    paths.iter().min().map(|path| path.trim_end_matches('\\'))
}

fn native_disks(volume: &str) -> Option<Vec<u32>> {
    // With the trailing separator this would open the root folder instead.
    access::read_scoped(volume.trim_end_matches('\\'), volume_disks).ok()
}

/// Every volume with the paths it is mounted at.
fn native_mounts() -> Vec<(String, Vec<String>)> {
    struct Search(HANDLE);
    impl Drop for Search {
        fn drop(&mut self) {
            let _ = unsafe { FindVolumeClose(self.0) };
        }
    }
    let mut mounts = Vec::new();
    // `\\?\Volume{…}\` is 49 characters long with its terminator.
    let mut name = [0u16; 64];
    let Ok(search) = (unsafe { FindFirstVolumeW(&mut name) }).map(Search) else {
        return mounts;
    };
    loop {
        let volume = from_wide(&name);
        let paths = mount_paths(&volume);
        mounts.push((volume, paths));
        if unsafe { FindNextVolumeW(search.0, &mut name) }.is_err() {
            return mounts;
        }
    }
}

fn mount_paths(volume: &str) -> Vec<String> {
    let volume = wide(volume);
    let mut list = vec![0u16; 512];
    loop {
        let mut needed = 0;
        let result = unsafe {
            GetVolumePathNamesForVolumeNameW(PCWSTR(volume.as_ptr()), Some(&mut list), &mut needed)
        };
        match result {
            Ok(()) => {
                return list
                    .split(|&unit| unit == 0)
                    .take_while(|path| !path.is_empty())
                    .map(String::from_utf16_lossy)
                    .collect();
            }
            Err(error)
                if error.code() == ERROR_MORE_DATA.to_hresult()
                    && needed as usize > list.len()
                    && needed <= MAX_PATHS =>
            {
                list.resize(needed as usize, 0);
            }
            Err(_) => return Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn only_volumes_without_a_letter_are_listed_once_by_their_folder() {
        let mounts = vec![
            ("system".into(), paths(&["C:\\"])),
            ("both".into(), paths(&["D:\\", "C:\\Mounts\\Both\\"])),
            ("recovery".into(), vec![]),
            ("data".into(), paths(&["C:\\Mounts\\Data\\", "C:\\Data\\"])),
            ("spanned".into(), paths(&["C:\\Mounts\\Spanned\\"])),
            ("gone".into(), paths(&["C:\\Mounts\\Gone\\"])),
        ];
        let folders = folders_of(mounts, |volume| match volume {
            "data" => Some(vec![2]),
            "spanned" => Some(vec![1, 2]),
            "gone" => None,
            other => panic!("{other} has a letter or no folder, and was opened"),
        });
        assert_eq!(folders[&1], ["C:\\Mounts\\Spanned"]);
        assert_eq!(folders[&2], ["C:\\Data", "C:\\Mounts\\Spanned"]);
        assert_eq!(folders.len(), 2);
    }

    #[test]
    fn reads_are_seldom_and_one_at_a_time() {
        let (sink, replies) = mpsc::channel();
        let mut mounts = FolderMounts::with_reader(Arc::new(|| {
            Folders::from([(3, vec!["C:\\Mounts\\Data".to_owned()])])
        }));
        let start = Instant::now();
        let wait = Duration::from_secs(5);
        let sync = |mounts: &mut FolderMounts, after: Duration, changed: bool| {
            mounts.sync(start + after, changed, &sink, |folders| folders);
        };
        sync(&mut mounts, Duration::ZERO, false);
        // Still being read, as far as the tracker knows.
        sync(&mut mounts, REFRESH_AFTER * 2, true);
        mounts.apply(replies.recv_timeout(wait).unwrap());
        assert!(replies.try_recv().is_err());
        assert_eq!(mounts.on(3), ["C:\\Mounts\\Data"]);
        assert!(mounts.on(0).is_empty());

        sync(&mut mounts, Duration::from_secs(1), false);
        assert!(!mounts.reading, "nothing changed");
        sync(&mut mounts, Duration::from_secs(20), true);
        assert!(!mounts.reading, "its volumes are not mounted yet");
        sync(&mut mounts, Duration::from_secs(20) + SETTLES_IN, false);
        assert!(mounts.reading);
        mounts.apply(replies.recv_timeout(wait).unwrap());
        sync(&mut mounts, Duration::from_secs(30) + REFRESH_AFTER, false);
        assert!(mounts.reading);
    }

    #[test]
    fn the_system_volume_has_its_letter() {
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        assert!(
            native_mounts()
                .iter()
                .any(|(volume, paths)| volume.starts_with(r"\\?\Volume{")
                    && paths.iter().any(|path| path.eq_ignore_ascii_case(&system)))
        );
    }
}
