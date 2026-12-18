//! The self-check's fixed catalog: which checks exist, the group each one
//! belongs to, and the locale keys of their titles. No user-visible text
//! lives here; the texts are in `locales/*/hardware.json`.

/// The four groups the self-check panel shows and lets the user toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CheckGroup {
    HardwareHealth,
    Performance,
    Peripherals,
    Optimization,
}

impl CheckGroup {
    pub const ALL: [CheckGroup; 4] = [
        CheckGroup::HardwareHealth,
        CheckGroup::Performance,
        CheckGroup::Peripherals,
        CheckGroup::Optimization,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CheckGroup::HardwareHealth => "hardwareHealth",
            CheckGroup::Performance => "performance",
            CheckGroup::Peripherals => "peripherals",
            CheckGroup::Optimization => "optimization",
        }
    }

    pub fn title_key(self) -> &'static str {
        match self {
            CheckGroup::HardwareHealth => "hardware.check.group.hardwareHealth",
            CheckGroup::Performance => "hardware.check.group.performance",
            CheckGroup::Peripherals => "hardware.check.group.peripherals",
            CheckGroup::Optimization => "hardware.check.group.optimization",
        }
    }
}

/// One entry of the catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckDef {
    pub id: &'static str,
    pub group: CheckGroup,
    pub title_key: &'static str,
}

macro_rules! defs {
    ($($id:literal => $group:ident, $title:literal;)*) => {
        pub const CHECK_DEFS: &[CheckDef] = &[
            $(CheckDef { id: $id, group: CheckGroup::$group, title_key: $title },)*
        ];
    };
}

defs! {
    "cpu.temperature" => HardwareHealth, "hardware.check.cpuTemperature";
    "memory.usage" => HardwareHealth, "hardware.check.memoryUsage";
    "disk.health" => HardwareHealth, "hardware.check.diskHealth";
    "disk.response" => HardwareHealth, "hardware.check.diskResponse";
    "sensors.available" => HardwareHealth, "hardware.check.sensors";
    "service.connection" => HardwareHealth, "hardware.check.service";
    "devices.problems" => HardwareHealth, "hardware.check.deviceProblems";
    "cpu.load" => Performance, "hardware.check.cpuLoad";
    "cpu.frequency" => Performance, "hardware.check.cpuFrequency";
    "gpu.load" => Performance, "hardware.check.gpuLoad";
    "network.link" => Performance, "hardware.check.networkLink";
    "peripherals.usb" => Peripherals, "hardware.check.usb";
    "peripherals.display" => Peripherals, "hardware.check.display";
    "peripherals.audio" => Peripherals, "hardware.check.audio";
    "peripherals.bluetooth" => Peripherals, "hardware.check.bluetooth";
    "optimization.startup" => Optimization, "hardware.check.startup";
    "optimization.diskSpace" => Optimization, "hardware.check.diskSpace";
    "optimization.cleanup" => Optimization, "hardware.check.cleanup";
    "optimization.apps" => Optimization, "hardware.check.apps";
}

/// The definition of a catalog entry; panics on an unknown id, which can only
/// be a typo in `rules`.
pub fn def(id: &'static str) -> &'static CheckDef {
    CHECK_DEFS
        .iter()
        .find(|def| def.id == id)
        .unwrap_or_else(|| panic!("unknown check id: {id}"))
}

#[cfg(test)]
mod tests {
    use super::{CHECK_DEFS, CheckGroup, def};
    use std::collections::HashSet;

    #[test]
    fn every_check_id_is_unique_and_every_group_has_checks() {
        let ids: HashSet<_> = CHECK_DEFS.iter().map(|def| def.id).collect();
        assert_eq!(ids.len(), CHECK_DEFS.len());
        for group in CheckGroup::ALL {
            assert!(
                CHECK_DEFS.iter().any(|def| def.group == group),
                "group {} has no checks",
                group.key()
            );
        }
        assert_eq!(def("cpu.temperature").group, CheckGroup::HardwareHealth);
    }
}
