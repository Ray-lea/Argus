//! The disk with Windows on it, told by the volume it holds and named as its
//! channels are.

use super::*;
use crate::hardware::{DiskInfo, DiskStats};

fn disk(model: &str, size: u64, volumes: &[&str]) -> DiskStats {
    DiskStats {
        info: Arc::new(DiskInfo {
            model: model.into(),
            size,
            volumes: volumes.iter().map(|v| (*v).to_owned()).collect(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn hardware(disks: Vec<DiskStats>) -> Hardware {
    Hardware {
        disks,
        ..Default::default()
    }
}

#[test]
fn the_system_disk_is_the_one_holding_its_volume() {
    let hw = hardware(vec![
        disk("Contoso Data", 4 << 40, &["D:"]),
        disk("Contoso System", 1 << 40, &["C:", "E:"]),
    ]);
    let id = disk_with(&hw, "c:").expect("a disk");
    assert_eq!(disk_id(&hw, &hw.disks[1].info).unwrap(), id.as_bytes());
    assert_ne!(disk_with(&hw, "D:"), Some(id));
    assert_eq!(disk_with(&hw, "F:"), None);
}

#[test]
fn a_disk_like_another_is_not_named() {
    let hw = hardware(vec![
        disk("Contoso", 1 << 40, &["C:"]),
        disk("Contoso", 1 << 40, &["D:"]),
    ]);
    assert_eq!(disk_with(&hw, "C:"), None);
    assert_eq!(disk_with(&hardware(Vec::new()), "C:"), None);
}
