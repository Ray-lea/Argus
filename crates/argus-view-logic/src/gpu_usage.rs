//! GPU usage of several processes. Independent engines run
//! concurrently: contributions to each physical engine add up first, then the
//! busiest engine counts; already-reduced percentages are never added.
use argus_core::ProcessRow;
use std::borrow::Borrow;
use std::collections::HashMap;

/// One physical engine's share: `id` names the adapter and node, so engines
/// with the same display name on different nodes or GPUs stay apart.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineUsage {
    pub id: String,
    pub name: String,
    pub util: f64,
}

/// A process's or a group's GPU figure, its busiest engine, and the sparse
/// engine contributions behind it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuUsage {
    pub gpu: f64,
    pub engine: Option<String>,
    pub engines: Vec<EngineUsage>,
    /// Independent accelerator totals, allocated only on machines reporting them.
    pub npu: Option<Box<GpuUsage>>,
}

impl GpuUsage {
    pub fn of_npu(process: &ProcessRow, luid: Option<u64>) -> Option<Self> {
        let n = process.npu.as_ref().filter(|_| !process.counters_pending)?;
        let engines = n
            .engines
            .iter()
            .filter(|e| luid.is_none() || e.adapter() == luid)
            .map(|e| EngineUsage {
                id: e.id.to_string(),
                name: e.name.to_string(),
                util: f64::from(e.util),
            })
            .collect();
        Some(Self {
            gpu: if luid.is_none() {
                f64::from(n.util)
            } else {
                0.
            },
            engine: n
                .engine
                .as_deref()
                .filter(|_| luid.is_none())
                .map(str::to_owned),
            engines,
            npu: None,
        })
    }

    /// A process's reading as the snapshot reports it; a missing figure is not finite.
    pub fn of_process(process: &ProcessRow) -> Self {
        Self {
            gpu: f64::from(process.gpu),
            npu: Self::of_npu(process, None).map(Box::new),
            engine: process.gpu_engine.as_deref().map(str::to_owned),
            engines: process
                .gpu_engines
                .iter()
                .map(|engine| EngineUsage {
                    id: engine.id.to_string(),
                    name: engine.name.to_string(),
                    util: f64::from(engine.util),
                })
                .collect(),
        }
    }
}

/// The busiest physical engine across `rows`, which may themselves be aggregates.
/// A row without engine contributions counts on its own; invalid readings count as none.
pub fn aggregate<U: Borrow<GpuUsage>>(rows: impl IntoIterator<Item = U>) -> GpuUsage {
    const HASH_THRESHOLD: usize = 16;
    let mut engines: Vec<EngineUsage> = Vec::new();
    let mut index_by_id: Option<HashMap<String, usize>> = None;
    let mut unknown = 0f64;
    let mut neural = Vec::new();
    for row in rows {
        let row = row.borrow();
        if let Some(n) = row.npu.as_deref() {
            neural.push(n.clone());
        }
        let labeled;
        let list: &[EngineUsage] = if !row.engines.is_empty() {
            &row.engines
        } else if let Some(name) = row.engine.as_deref().filter(|name| !name.is_empty()) {
            // Older readings name only the busiest engine.
            labeled = [EngineUsage {
                id: format!("label:{name}"),
                name: name.to_owned(),
                util: row.gpu,
            }];
            &labeled
        } else {
            &[]
        };
        if list.is_empty() && row.gpu.is_finite() {
            unknown = unknown.max(row.gpu);
        }
        for engine in list {
            if !engine.util.is_finite() || engine.util <= 0. {
                continue;
            }
            let existing = if let Some(map) = &index_by_id {
                map.get(&engine.id).copied()
            } else {
                engines.iter().position(|known| known.id == engine.id)
            };
            match existing {
                Some(idx) => {
                    let known = &mut engines[idx];
                    known.name.clone_from(&engine.name);
                    known.util = (known.util + engine.util).min(100.);
                }
                None => {
                    let idx = engines.len();
                    engines.push(EngineUsage {
                        util: engine.util.min(100.),
                        ..engine.clone()
                    });
                    if let Some(map) = &mut index_by_id {
                        map.insert(engines[idx].id.clone(), idx);
                    } else if engines.len() > HASH_THRESHOLD {
                        index_by_id = Some(
                            engines
                                .iter()
                                .enumerate()
                                .map(|(i, e)| (e.id.clone(), i))
                                .collect(),
                        );
                    }
                }
            }
        }
    }
    let mut gpu = unknown.clamp(0., 100.);
    let mut engine = None;
    for candidate in &engines {
        if candidate.util > gpu {
            gpu = candidate.util;
            engine = Some(&candidate.name);
        }
    }
    GpuUsage {
        gpu,
        engine: engine.cloned(),
        engines,
        npu: (!neural.is_empty()).then(|| Box::new(aggregate(neural))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn engine(id: &str, util: f64) -> EngineUsage {
        named(id, util, id)
    }
    fn named(id: &str, util: f64, name: &str) -> EngineUsage {
        EngineUsage {
            id: id.into(),
            name: name.into(),
            util,
        }
    }
    fn row(engines: Vec<EngineUsage>) -> GpuUsage {
        GpuUsage {
            gpu: engines.iter().map(|e| e.util).fold(0., f64::max),
            engine: None,
            engines,
            npu: None,
        }
    }
    fn unknown(gpu: f64) -> GpuUsage {
        GpuUsage {
            gpu,
            ..GpuUsage::default()
        }
    }

    #[test]
    fn independent_engines_and_adapters_are_not_added_into_a_false_75_percent_group() {
        let result = aggregate([
            row(vec![engine("gpu0:0:0", 40.)]),
            row(vec![engine("gpu1:0:6", 35.)]),
        ]);
        assert_eq!(result.gpu, 40.);
        assert_eq!(result.engine.as_deref(), Some("gpu0:0:0"));
    }

    #[test]
    fn contributions_on_the_same_physical_node_add_and_saturate_at_100_percent() {
        let gpu = |a: f64, b: f64| {
            aggregate([
                row(vec![engine("gpu0:0:0", a)]),
                row(vec![engine("gpu0:0:0", b)]),
            ])
            .gpu
        };
        assert_eq!(gpu(40., 35.), 75.);
        assert_eq!(gpu(80., 35.), 100.);
    }

    #[test]
    fn a_process_secondary_engine_can_become_the_busiest_engine_of_its_group() {
        let result = aggregate([
            row(vec![engine("3d", 80.), engine("copy", 70.)]),
            row(vec![engine("copy", 40.)]),
        ]);
        assert_eq!(result.gpu, 100.);
        assert_eq!(result.engine.as_deref(), Some("copy"));
    }

    #[test]
    fn identical_engine_names_do_not_merge_different_nodes_or_physical_gpus() {
        let result = aggregate([
            row(vec![named("a:0:1", 40., "Copy")]),
            row(vec![named("a:0:2", 35., "Copy")]),
            row(vec![named("a:1:1", 20., "Copy")]),
        ]);
        assert_eq!(result.gpu, 40.);
        assert_eq!(result.engines.len(), 3);
    }

    #[test]
    fn section_aggregation_preserves_the_same_result_with_folded_application_groups() {
        let first = row(vec![engine("3d", 20.), engine("copy", 30.)]);
        let second = row(vec![engine("3d", 30.)]);
        let third = row(vec![engine("copy", 40.)]);
        let folded = aggregate([aggregate([&first, &second]), third.clone()]);
        assert_eq!(folded.gpu, aggregate([&first, &second, &third]).gpu);
        assert_eq!(folded.gpu, 70.);
    }

    #[test]
    fn unknown_and_invalid_engine_readings_do_not_create_invented_totals() {
        assert_eq!(aggregate([unknown(40.), unknown(35.)]).gpu, 40.);
        assert_eq!(
            aggregate([
                row(vec![engine("a", f64::NAN)]),
                row(vec![engine("a", f64::INFINITY)]),
                unknown(-5.),
            ])
            .gpu,
            0.,
        );
    }

    #[test]
    fn snapshot_processes_read_their_engines_or_the_engine_label() {
        let process = argus_core::ProcessRow {
            gpu: 30.,
            gpu_engine: Some("GPU 0 - 3D".into()),
            gpu_engines: vec![argus_core::gpu_process::GpuEngineUsage {
                id: "1:0:0".into(),
                name: "GPU 0 - 3D".into(),
                util: 30.,
            }],
            ..Default::default()
        };
        let reading = GpuUsage::of_process(&process);
        assert_eq!(reading.engines, [named("1:0:0", 30., "GPU 0 - 3D")]);
        // Without contributions the engine label stands for the reading.
        let labeled = argus_core::ProcessRow {
            gpu: 40.,
            gpu_engine: Some("GPU 0 - 3D".into()),
            ..Default::default()
        };
        let result = aggregate([
            GpuUsage::of_process(&labeled),
            GpuUsage::of_process(&labeled),
        ]);
        assert_eq!(
            (result.gpu, result.engine.as_deref()),
            (80., Some("GPU 0 - 3D"))
        );
        assert_eq!(
            aggregate([GpuUsage::of_process(&argus_core::ProcessRow::default())]).gpu,
            0.
        );
    }
}
