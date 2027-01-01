//! Keeps telemetry from waking an adapter that powers down when idle.
//!
//! The discrete GPU of a hybrid laptop turns itself off (D3) while nothing
//! uses it. A query that its driver answers from the hardware turns it on
//! again: the NVML, ADL and IGCL calls, and the D3DKMT adapter and node perf
//! data. Sent with every sample, they wake the adapter each time, and sent to
//! an adapter that is on but idle, they never let it turn off. The scheduler
//! and memory statistics come from the graphics kernel alone and are read
//! regardless.

use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
    CR_SUCCESS, MAX_DEVICE_ID_LEN,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_PowerData, DEVPROP_TYPE_BINARY, DEVPROPTYPE,
};
use windows::Win32::System::Power::{
    CM_POWER_DATA, PowerDeviceD0, PowerDeviceD1, PowerDeviceD2, PowerDeviceD3,
};
use windows::core::PCWSTR;

/// `D3DKMT_ADAPTERTYPE` bits of an adapter Windows powers down when idle: the
/// discrete GPU of a hybrid system, and any adapter under runtime power
/// management (WDDM 2.9).
const HYBRID_DISCRETE: u32 = 0x10;
const RUNTIME_POWER_MANAGEMENT: u32 = 0x2000;

/// How often an adapter that is on but idle is still asked. It has to stay on
/// this long with nothing asked of it first, which shows that something else
/// keeps it on; an adapter left alone turns off within seconds. Vendor energy
/// counters accept intervals up to 30 s, so the readings stay continuous.
const IDLE_READ_EVERY: Duration = Duration::from_secs(20);

/// How often the power state of an adapter that is not known to power down is
/// looked at, to notice one that does without its type saying so. Reading the
/// state takes about 0.2 ms.
const STATE_EVERY: Duration = Duration::from_secs(5);

/// How long an adapter is still asked after its driver reported work that the
/// engine counters do not show. On some laptops they miss CUDA (#543), so
/// between two bursts of it the adapter looks idle, and the next burst would
/// show as zero until the next idle read. Only then does asking keep the
/// adapter on for this much longer.
const FOLLOW_UNCOUNTED: Duration = Duration::from_secs(30);

/// From what core use, percent, on. Asking may itself show as a percent or so
/// and must not keep the adapter on.
const UNCOUNTED_PERCENT: f32 = 5.0;

pub(super) fn powers_down(adapter_type: u32) -> bool {
    adapter_type & (HYBRID_DISCRETE | RUNTIME_POWER_MANAGEMENT) != 0
}

/// An adapter's device in the PnP tree, kept by instance ID: a device node
/// handle belongs to the enumeration that returned it.
#[derive(Clone)]
pub(in crate::hardware) struct Device(Vec<u16>);

impl Device {
    pub(super) fn instance_id(&self) -> String {
        crate::util::from_wide(&self.0)
    }

    pub fn of(node: u32) -> Option<Self> {
        let mut id = vec![0u16; MAX_DEVICE_ID_LEN as usize + 1];
        (unsafe { CM_Get_Device_IDW(node, &mut id, 0) } == CR_SUCCESS).then_some(Self(id))
    }

    /// Whether the device is in D0, from the state PnP keeps for its node;
    /// nothing is sent to the device. None when the node is gone or names no
    /// state.
    pub fn working(&self) -> Option<bool> {
        Self::state(self.locate()?)
    }

    pub(super) fn locate(&self) -> Option<u32> {
        let mut node = 0;
        (unsafe {
            CM_Locate_DevNodeW(&mut node, PCWSTR(self.0.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
        } == CR_SUCCESS)
            .then_some(node)
    }

    fn state(node: u32) -> Option<bool> {
        let mut data = CM_POWER_DATA::default();
        let mut size = size_of::<CM_POWER_DATA>() as u32;
        let mut kind = DEVPROPTYPE::default();
        let status = unsafe {
            CM_Get_DevNode_PropertyW(
                node,
                &DEVPKEY_Device_PowerData,
                &mut kind,
                Some((&raw mut data).cast()),
                &mut size,
                0,
            )
        };
        if status != CR_SUCCESS
            || kind != DEVPROP_TYPE_BINARY
            || (size as usize) < std::mem::offset_of!(CM_POWER_DATA, PD_Capabilities)
        {
            return None;
        }
        let state = data.PD_MostRecentPowerState;
        if state == PowerDeviceD0 {
            Some(true)
        } else if [PowerDeviceD1, PowerDeviceD2, PowerDeviceD3].contains(&state) {
            Some(false)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Ask the driver.
    Read,
    /// On but idle: asking would keep it on, so the last readings stand.
    Keep,
    /// Powered down: asking would wake it, and there is nothing to read.
    Asleep,
}

/// Decides, sample by sample, whether an adapter's driver is asked.
pub(super) struct Gate {
    /// Windows powers the adapter down when idle: its type says so, or it
    /// has been seen powered down.
    powers_down: bool,
    /// Whether the adapter was powered down on the previous sample, so a wake
    /// into D0 refreshes the cleared driver readings once and unknown PnP
    /// states do not drop the sleeping state.
    asleep: bool,
    read_at: Option<Instant>,
    /// The driver's last answer reported work that the counters do not show.
    uncounted: bool,
    /// Until when such work is followed.
    follow_until: Option<Instant>,
    /// The power state as last looked at, and when.
    looked: Option<(Instant, Option<bool>)>,
    #[cfg(test)]
    pub last: Option<Access>,
}

impl Gate {
    pub fn new(powers_down: bool) -> Self {
        Self {
            powers_down,
            asleep: false,
            read_at: None,
            uncounted: false,
            follow_until: None,
            looked: None,
            #[cfg(test)]
            last: None,
        }
    }

    #[cfg(test)]
    pub fn powers_down(&self) -> bool {
        self.powers_down
    }

    /// Decides for this sample. `worked`: the engine counters show work in
    /// this interval. `busy`: its driver reported work when last asked. The
    /// power state of an adapter that powers down is read with every sample,
    /// before its driver may be asked: work in the interval only shows it was
    /// on at some point, and it may have powered down since, however short
    /// the interval. Other adapters count work as being on, and have their
    /// state looked at every `STATE_EVERY`.
    pub fn sample(
        &mut self,
        device: Option<&Device>,
        worked: bool,
        busy: bool,
        now: Instant,
    ) -> Access {
        self.sample_with(|| device.and_then(Device::working), worked, busy, now)
    }

    /// `sample`, with the power state read by `read_state`.
    fn sample_with(
        &mut self,
        read_state: impl FnOnce() -> Option<bool>,
        worked: bool,
        busy: bool,
        now: Instant,
    ) -> Access {
        let working = match self.looked {
            _ if worked && !self.powers_down => Some(true),
            Some((at, state))
                if !self.powers_down && now.saturating_duration_since(at) < STATE_EVERY =>
            {
                state
            }
            _ => {
                let state = read_state();
                self.looked = Some((now, state));
                state
            }
        };
        let access = self.decide(working, worked || busy, now);
        #[cfg(test)]
        {
            self.last = Some(access);
        }
        access
    }

    /// Takes note of the core use the driver reported and of whether the
    /// engine counters showed any work in the same interval (`counted`).
    pub fn answered(&mut self, util: f32, counted: bool, now: Instant) {
        let uncounted = util >= UNCOUNTED_PERCENT && !counted;
        // Alone, one may be the end of work counted in the interval before.
        if uncounted && (self.uncounted || self.follows(now)) {
            self.follow_until = Some(now + FOLLOW_UNCOUNTED);
        }
        self.uncounted = uncounted;
    }

    fn follows(&self, now: Instant) -> bool {
        self.follow_until.is_some_and(|until| now < until)
    }

    /// `working` is the device's power state where known, `active` whether
    /// the adapter did work in this interval that no query of ours caused.
    fn decide(&mut self, working: Option<bool>, active: bool, now: Instant) -> Access {
        if working == Some(false) {
            self.powers_down = true;
            self.asleep = true;
            self.uncounted = false;
            self.follow_until = None;
            return Access::Asleep;
        }
        // Asleep, and the state unknown now: work earlier in the interval
        // does not show it is still on, so only a read state of D0 wakes it.
        if self.asleep && working.is_none() {
            return Access::Asleep;
        }
        let woke = std::mem::replace(&mut self.asleep, false);
        let due = self
            .read_at
            .is_none_or(|at| now.saturating_duration_since(at) >= IDLE_READ_EVERY);
        if !self.powers_down || active || woke || due || self.follows(now) {
            self.read_at = Some(now);
            Access::Read
        } else {
            Access::Keep
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn an_adapter_that_never_powers_down_is_asked_with_every_sample() {
        let start = Instant::now();
        let mut gate = Gate::new(powers_down(0x0b));
        for second in 0..60 {
            for working in [Some(true), None] {
                assert_eq!(gate.decide(working, false, at(start, second)), Access::Read);
            }
        }
    }

    #[test]
    fn a_powered_down_adapter_is_never_asked() {
        let start = Instant::now();
        // Not marked by its type: the observed state alone decides.
        let mut gate = Gate::new(false);
        for second in 0..120 {
            assert_eq!(
                gate.decide(Some(false), second % 7 == 0, at(start, second)),
                Access::Asleep
            );
        }
    }

    #[test]
    fn an_idle_adapter_is_left_alone_long_enough_to_power_down() {
        let start = Instant::now();
        for adapter_type in [HYBRID_DISCRETE | 1, RUNTIME_POWER_MANAGEMENT | 1] {
            let mut gate = Gate::new(powers_down(adapter_type));
            // The first sample reads; an idle adapter is then asked once per
            // period only, and only while it stays on unasked.
            let reads: Vec<u64> = (0..=45)
                .filter(|&second| gate.decide(Some(true), false, at(start, second)) == Access::Read)
                .collect();
            assert_eq!(reads, [0, 20, 40]);
        }
    }

    #[test]
    fn work_on_the_adapter_brings_every_sample_back_and_idling_ends_it() {
        let start = Instant::now();
        let mut gate = Gate::new(true);
        assert_eq!(gate.decide(Some(true), false, start), Access::Read);
        assert_eq!(gate.decide(Some(true), false, at(start, 1)), Access::Keep);
        for second in 2..10 {
            assert_eq!(
                gate.decide(Some(true), true, at(start, second)),
                Access::Read
            );
        }
        // Idle again: nothing is asked while it powers down.
        for second in 10..15 {
            assert_eq!(
                gate.decide(Some(true), false, at(start, second)),
                Access::Keep
            );
        }
        assert_eq!(
            gate.decide(Some(false), false, at(start, 15)),
            Access::Asleep
        );
        // Waking into D0 refreshes wiped readings once, then waits a full idle
        // window so the adapter can power down again.
        assert_eq!(gate.decide(Some(true), false, at(start, 16)), Access::Read);
        for second in 17..36 {
            assert_eq!(
                gate.decide(Some(true), false, at(start, second)),
                Access::Keep
            );
        }
        assert_eq!(gate.decide(Some(true), false, at(start, 36)), Access::Read);
    }

    /// The seconds of `range` in which the driver is asked, on an adapter
    /// whose core use at each second is `load`, none of it in the counters.
    fn reads(
        gate: &mut Gate,
        start: Instant,
        range: std::ops::Range<u64>,
        load: impl Fn(u64) -> f32,
    ) -> Vec<u64> {
        let mut busy = false;
        range
            .filter(|&second| {
                let now = at(start, second);
                let read = gate.decide(Some(true), busy, now) == Access::Read;
                if read {
                    busy = load(second) > 0.0;
                    gate.answered(load(second), false, now);
                }
                read
            })
            .collect()
    }

    #[test]
    fn bursts_of_work_the_counters_miss_are_followed() {
        for (on, period) in [(3, 8), (5, 12), (10, 30)] {
            let start = Instant::now();
            let mut gate = Gate::new(true);
            let load = |second: u64| if second % period < on { 40.0 } else { 0.0 };
            let asked = reads(&mut gate, start, 0..600, load);
            // Found at the first read, and not lost between bursts.
            assert_eq!(asked.len(), 600, "{on} s of every {period} s");
        }
    }

    #[test]
    fn following_ends_after_the_work_and_when_the_adapter_powers_down() {
        let start = Instant::now();
        let mut gate = Gate::new(true);
        let load = |second: u64| if second < 5 { 40.0 } else { 0.0 };
        let asked = reads(&mut gate, start, 0..60, load);
        // Last seen at work at 4 s and followed for 30 s, then left alone
        // for as long as any idle adapter.
        assert_eq!(asked, (0..34).chain([53]).collect::<Vec<_>>());

        let mut gate = Gate::new(true);
        reads(&mut gate, start, 0..3, |_| 40.0);
        assert_eq!(
            gate.decide(Some(false), false, at(start, 3)),
            Access::Asleep
        );
        assert_eq!(gate.decide(Some(true), false, at(start, 4)), Access::Read);
        assert_eq!(gate.decide(Some(true), false, at(start, 5)), Access::Keep);
    }

    #[test]
    fn an_idle_adapter_is_not_followed() {
        let start = Instant::now();
        // What asking may cause by itself, however often it shows.
        let mut gate = Gate::new(true);
        for second in 0..10 {
            gate.answered(1.0, false, at(start, second));
        }
        assert!(!gate.follows(at(start, 10)));
        // The end of work that the counters did show.
        gate.answered(60.0, true, at(start, 10));
        gate.answered(30.0, false, at(start, 11));
        gate.answered(0.0, false, at(start, 12));
        assert!(!gate.follows(at(start, 12)));
    }

    #[test]
    fn work_earlier_in_the_interval_does_not_show_the_adapter_is_still_on() {
        // The shown window's cadence, a late one, background and tray.
        for interval in [1, 2, 5, 30] {
            let start = Instant::now();
            let next = |n: u64| at(start, n * interval);
            let mut gate = Gate::new(true);
            assert_eq!(
                gate.sample_with(|| Some(true), true, false, start),
                Access::Read
            );
            // The adapter worked after the last sample and has powered down
            // since. Asking it now would wake it.
            let mut looked = false;
            let access = gate.sample_with(
                || {
                    looked = true;
                    Some(false)
                },
                true,
                true,
                next(1),
            );
            assert!(looked, "state read after {interval} s");
            assert_eq!(access, Access::Asleep, "after {interval} s");
            // Asleep and the state unknown: the work counted before is no
            // reason to ask either.
            assert_eq!(
                gate.sample_with(|| None, true, true, next(2)),
                Access::Asleep
            );
            // Back in D0 and working: asked with every sample, the state
            // read before each.
            for n in 3..6 {
                let mut looked = false;
                let access = gate.sample_with(
                    || {
                        looked = true;
                        Some(true)
                    },
                    true,
                    false,
                    next(n),
                );
                assert!(looked);
                assert_eq!(access, Access::Read);
            }
        }
    }

    #[test]
    fn a_working_adapter_not_known_to_power_down_costs_no_state_reads() {
        let start = Instant::now();
        let mut gate = Gate::new(false);
        assert_eq!(
            gate.sample_with(|| Some(true), false, false, start),
            Access::Read
        );
        for second in 1..30 {
            let access = gate.sample_with(|| panic!("state read"), true, false, at(start, second));
            assert_eq!(access, Access::Read);
        }
    }

    #[test]
    fn an_adapter_seen_powered_down_is_treated_as_one_that_powers_down() {
        let start = Instant::now();
        let mut gate = Gate::new(false);
        assert_eq!(gate.decide(Some(true), false, start), Access::Read);
        assert_eq!(gate.decide(Some(true), false, at(start, 1)), Access::Read);
        assert_eq!(
            gate.decide(Some(false), false, at(start, 2)),
            Access::Asleep
        );
        // An unknown state while asleep neither wakes it nor drops low-power,
        // work counted in the interval included.
        assert_eq!(gate.decide(None, false, at(start, 3)), Access::Asleep);
        assert_eq!(gate.decide(None, true, at(start, 3)), Access::Asleep);
        // Once confirmed back in D0, it reads once and then holds off while idle.
        assert_eq!(gate.decide(Some(true), false, at(start, 4)), Access::Read);
        assert_eq!(gate.decide(Some(true), false, at(start, 5)), Access::Keep);
        assert_eq!(gate.decide(None, false, at(start, 6)), Access::Keep);
        assert_eq!(gate.decide(None, true, at(start, 7)), Access::Read);
    }

    #[test]
    #[ignore = "Requires live Windows graphics adapters"]
    fn live_adapter_power_state() {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            DIGCF_PRESENT, GUID_DEVCLASS_DISPLAY, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
            SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        };
        let set = unsafe {
            SetupDiGetClassDevsW(Some(&GUID_DEVCLASS_DISPLAY), None, None, DIGCF_PRESENT)
        }
        .unwrap();
        let mut devices = Vec::new();
        for index in 0..256 {
            let mut device = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if unsafe { SetupDiEnumDeviceInfo(set, index, &mut device) }.is_err() {
                break;
            }
            devices.extend(Device::of(device.DevInst));
        }
        // The IDs outlive the enumeration they came from.
        unsafe { SetupDiDestroyDeviceInfoList(set) }.unwrap();
        assert!(!devices.is_empty(), "no display device");
        for device in devices {
            let rounds = 1000;
            let started = Instant::now();
            let mut node = None;
            for _ in 0..rounds {
                node = device.locate();
            }
            let locate = started.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
            let started = Instant::now();
            let mut working = None;
            for _ in 0..rounds {
                working = node.and_then(Device::state);
            }
            println!(
                "{}",
                serde_json::json!({"working": working, "locateMicros": locate,
                    "stateMicros": started.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)})
            );
        }
    }
}
