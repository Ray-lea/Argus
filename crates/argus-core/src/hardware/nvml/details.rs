//! Optional NVML metrics. The PCIe throughput queries each wait for a driver
//! observation window, so only a background reader issues them.
use super::{Device, GPU_IS_LOST, Nvml, Query, Return, SUCCESS, export};
use crate::hardware::{GpuDetails, GpuPolicy, gpu::power, vendor_gpu::Pci};
use std::{
    sync::{Arc, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use windows::{Win32::Foundation::HMODULE, core::s};

type Mask = unsafe extern "C" fn(Device, *mut u64) -> Return;
type Pcie = unsafe extern "C" fn(Device, u32, *mut u32) -> Return;
type Fields = unsafe extern "C" fn(Device, i32, *mut Field) -> Return;

// nvmlFieldValue_t, including the 8-byte nvmlValue_t union.
#[repr(C)]
#[derive(Default)]
struct Field {
    id: u32,
    scope: u32,
    timestamp: i64,
    latency: i64,
    kind: i32,
    status: i32,
    value: u64,
}
impl Field {
    fn new(id: u32) -> Self {
        Self {
            id,
            status: -1,
            ..Default::default()
        }
    }
    fn number(&self) -> Option<f32> {
        if self.status != SUCCESS {
            return None;
        }
        let v = match self.kind {
            0 => f64::from_bits(self.value) as f32,
            1 | 2 => self.value as u32 as f32,
            3 => self.value as f32,
            4 => self.value as i64 as f32,
            5 => self.value as i32 as f32,
            6 => self.value as u16 as f32,
            _ => return None,
        };
        v.is_finite().then_some(v)
    }
}

#[derive(Default)]
pub(super) struct Queries {
    fields: Option<Fields>,
    reasons: Option<Mask>,
    generation: Option<Query>,
    width: Option<Query>,
    replays: Option<Query>,
    pcie: Option<Pcie>,
}
impl Queries {
    pub(super) unsafe fn load(module: HMODULE) -> Self {
        unsafe {
            Self {
                fields: export(module, s!("nvmlDeviceGetFieldValues")),
                reasons: export(module, s!("nvmlDeviceGetCurrentClocksEventReasons"))
                    .or_else(|| export(module, s!("nvmlDeviceGetCurrentClocksThrottleReasons"))),
                generation: export(module, s!("nvmlDeviceGetCurrPcieLinkGeneration")),
                width: export(module, s!("nvmlDeviceGetCurrPcieLinkWidth")),
                replays: export(module, s!("nvmlDeviceGetPcieReplayCounter")),
                pcie: export(module, s!("nvmlDeviceGetPcieThroughput")),
            }
        }
    }
}
impl Nvml {
    pub(in crate::hardware) fn details(
        &self,
        pci: Pci,
        reader: &mut Throughput,
        node: Option<&power::Device>,
        now: Instant,
    ) -> Option<GpuDetails> {
        let mut devices = self
            .devices
            .iter()
            .filter(|&&(b, d, f, _)| (b, d, f) == pci);
        let device = devices.next()?.3;
        if devices.next().is_some() {
            return None;
        }
        let ok = |status| {
            if status == GPU_IS_LOST {
                self.gpu_lost.store(true, Ordering::Relaxed);
            }
            status == SUCCESS
        };
        let query = |f: Option<Query>| {
            let mut v = 0;
            ok(unsafe { f?(device, &mut v) }).then_some(v)
        };
        let q = &self.details;
        let mut result = GpuDetails {
            generation: query(q.generation).filter(|n| (1..=7).contains(n)),
            lanes: query(q.width).filter(|v| matches!(v, 1 | 2 | 4 | 8 | 12 | 16 | 32)),
            replays: query(q.replays),
            policy: q.reasons.and_then(|f| {
                let mut mask = 0;
                ok(unsafe { f(device, &mut mask) }).then_some(GpuPolicy::Nvml(mask))
            }),
            ..Default::default()
        };
        if let Some(fields) = q.fields {
            let mut values = [Field::new(185), Field::new(186), Field::new(82)];
            if ok(unsafe { fields(device, values.len() as i32, values.as_mut_ptr()) }) {
                result.memory_c = values[2].number().filter(|v| (1.0..=160.).contains(v));
                let watts = |f: &Field| {
                    f.number()
                        .filter(|v| (0.0..=2_000_000.).contains(v))
                        .map(|v| v / 1000.)
                };
                result.average_watts = watts(&values[0]);
                result.instant_watts = watts(&values[1]);
                for field in values {
                    ok(field.status);
                }
            }
        }
        if !self.gpu_lost.load(Ordering::Relaxed)
            && let (Some(call), Some(node)) = (q.pcie, node)
        {
            reader.request(now, call, device, node);
        }
        Some(result)
    }
}

struct Reply {
    at: Instant,
    tx: Option<u32>,
    rx: Option<u32>,
    unsupported: bool,
}
struct Worker {
    request: mpsc::SyncSender<Instant>,
    reply: mpsc::Receiver<Reply>,
}
#[derive(Default)]
pub(in crate::hardware) struct Throughput {
    worker: Option<Worker>,
    last: Option<Instant>,
    pending: bool,
    unsupported: bool,
    cache: Option<Reply>,
}
impl Throughput {
    fn request(&mut self, now: Instant, call: Pcie, device: Device, node: &power::Device) {
        if self.pending
            || self.unsupported
            || self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(2))
        {
            return;
        }
        self.last = Some(now);
        if self.worker.is_none() {
            let (request, rx) = mpsc::sync_channel::<Instant>(1);
            let (tx, reply) = mpsc::sync_channel(1);
            // NVML handles are thread-safe and process-wide. This worker is
            // retired with its adapter or on any handle refresh.
            let handle = device as usize;
            let node = node.clone();
            if std::thread::Builder::new()
                .name("argus-gpu-pcie".into())
                .spawn(move || {
                    crate::privilege::lower_current_thread_priority();
                    while let Ok(at) = rx.recv() {
                        let sample = |dir| {
                            if at.elapsed() > Duration::from_secs(1) || node.working() != Some(true)
                            {
                                return (None, false);
                            }
                            let mut v = 0;
                            let status = unsafe { call(handle as Device, dir, &mut v) };
                            ((status == SUCCESS).then_some(v), status == 3) // NVML_ERROR_NOT_SUPPORTED
                        };
                        let (out, a) = sample(0);
                        let (input, b) = sample(1);
                        if tx
                            .send(Reply {
                                at,
                                tx: out,
                                rx: input,
                                unsupported: a && b,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .is_err()
            {
                return;
            }
            self.worker = Some(Worker { request, reply });
        }
        if let Some(worker) = &self.worker {
            self.pending = worker.request.try_send(now).is_ok();
        }
    }
    pub(in crate::hardware) fn poll(&mut self) {
        if self.pending
            && let Some(worker) = &self.worker
            && let Ok(reply) = worker.reply.try_recv()
        {
            self.pending = false;
            self.unsupported = reply.unsupported;
            self.cache = Some(reply);
        }
    }
    pub(in crate::hardware) fn collect(&self, now: Instant, d: &mut Arc<GpuDetails>) {
        let cache = self
            .cache
            .as_ref()
            .filter(|r| now.saturating_duration_since(r.at) <= Duration::from_secs(6));
        let (tx, rx) = cache.map_or((None, None), |r| (r.tx, r.rx));
        if (d.tx_kbps, d.rx_kbps) != (tx, rx) {
            let d = Arc::make_mut(d);
            d.tx_kbps = tx;
            d.rx_kbps = rx;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regular_samples_include_both_power_series_temperature_and_link() {
        unsafe extern "C" fn fields(_: Device, count: i32, out: *mut Field) -> Return {
            let items = unsafe { std::slice::from_raw_parts_mut(out, count as usize) };
            for item in items {
                item.status = SUCCESS;
                item.kind = 1;
                item.value = match item.id {
                    185 => 14200,
                    186 => 15900,
                    82 => 55,
                    _ => return 2,
                };
            }
            SUCCESS
        }
        unsafe extern "C" fn count(_: *mut u32) -> Return {
            3
        }
        unsafe extern "C" fn handle(_: u32, _: *mut Device) -> Return {
            3
        }
        unsafe extern "C" fn info(_: Device, _: *mut super::super::PciInfo) -> Return {
            3
        }
        unsafe extern "C" fn link(_: Device, out: *mut u32) -> Return {
            unsafe { *out = 4 };
            SUCCESS
        }
        let nvml = Nvml {
            count,
            by_index: handle,
            pci_info: info,
            power_usage: None,
            power_limit: None,
            utilization: None,
            details: Queries {
                fields: Some(fields),
                generation: Some(link),
                ..Default::default()
            },
            devices: vec![(1, 0, 0, std::ptr::null_mut())],
            gpu_lost: Default::default(),
        };
        let mut reader = Throughput::default();
        for _ in 0..3 {
            let d = nvml
                .details((1, 0, 0), &mut reader, None, Instant::now())
                .unwrap();
            assert_eq!((d.average_watts, d.instant_watts), (Some(14.2), Some(15.9)));
            assert_eq!((d.memory_c, d.generation), (Some(55.), Some(4)));
        }
    }
    #[test]
    fn fields_validate_individual_results_and_layout() {
        assert_eq!(size_of::<Field>(), 40);
        assert_eq!(std::mem::offset_of!(Field, value), 32);
        let mut f = Field::new(82);
        f.kind = 1;
        f.value = 43;
        assert_eq!(f.number(), None);
        f.status = 3;
        assert_eq!(f.number(), None);
        f.status = SUCCESS;
        assert_eq!(f.number(), Some(43.));
        f.kind = 0;
        f.value = f64::NAN.to_bits();
        assert_eq!(f.number(), None);
        f.kind = 1;
        f.value = 0;
        assert_eq!(f.number(), Some(0.));
    }
    #[test]
    fn completed_transfer_frees_the_next_sample_without_an_extra_tick() {
        let now = Instant::now();
        let (request, _rx) = mpsc::sync_channel(1);
        let (tx, reply) = mpsc::sync_channel(1);
        let mut t = Throughput {
            pending: true,
            worker: Some(Worker { request, reply }),
            ..Default::default()
        };
        t.poll();
        assert!(t.pending);
        tx.send(Reply {
            at: now,
            tx: Some(100),
            rx: Some(200),
            unsupported: false,
        })
        .unwrap();
        t.poll();
        assert!(!t.pending);
        let mut d = Arc::new(GpuDetails::default());
        t.collect(now + Duration::from_secs(2), &mut d);
        assert_eq!((d.tx_kbps, d.rx_kbps), (Some(100), Some(200)));
    }
    #[test]
    fn traffic_expires_and_directions_are_independent() {
        let now = Instant::now();
        let t = Throughput {
            cache: Some(Reply {
                at: now,
                tx: Some(0),
                rx: None,
                unsupported: false,
            }),
            ..Default::default()
        };
        let mut d = Arc::new(GpuDetails::default());
        t.collect(now, &mut d);
        assert_eq!((d.tx_kbps, d.rx_kbps), (Some(0), None));
        t.collect(now + Duration::from_secs(7), &mut d);
        assert_eq!(d.tx_kbps, None);
    }
}
