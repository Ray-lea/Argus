//! The rules that give programs their priorities, efficiency mode and cores
//! as they start, with what each has done.

use argus_core::actions::Processors;
use argus_core::rules::{CoreChoice, RuleCores};
use serde_json::{Value, json};

use super::Sources;

pub(super) fn rules(sources: &dyn Sources) -> Value {
    let (rules, stats) = sources.rules();
    let empty = Default::default();
    json!({
        "rules": rules.iter().map(|rule| {
            let done = stats.get(&rule.id).unwrap_or(&empty);
            json!({
                "program": rule.name,
                "enabled": rule.enabled,
                "priority": rule.priority,
                "efficiencyMode": rule.efficiency,
                "ioPriority": rule.io_priority.map(|p| p.as_str()),
                "memoryPriority": rule.memory_priority.map(|p| p.as_str()),
                "cores": rule.cores.as_ref().map(cores),
                "applied": done.applied,
                "limitedByOthers": done.limited,
                "accessDenied": done.denied,
                "failed": done.failed,
            })
        }).collect::<Vec<_>>(),
        "note": "A rule acts on each new process of its program once. null means the rule leaves that as it is. The counts are of processes since Argus started or the rule was last changed; accessDenied needs administrator rights.",
    })
}

fn cores(cores: &RuleCores) -> Value {
    let choice = match &cores.choice {
        CoreChoice::All => json!("all"),
        CoreChoice::Performance => json!("performance"),
        CoreChoice::Efficient => json!("efficient"),
        CoreChoice::LowPower => json!("lowPower"),
        CoreChoice::LargeCache => json!("largeL3Cache"),
        CoreChoice::Cache { index } => json!({"l3Cache": index}),
        CoreChoice::Group { index } => json!({"processorGroup": index}),
        CoreChoice::Listed { processors, .. } => {
            json!({"logicalProcessors": logical_processors(processors)})
        }
    };
    json!({
        "choice": choice,
        "by": if cores.affinity { "affinity" } else { "cpuSets" },
    })
}

/// Logical processors as ranges, e.g. `0-7, 12`; with their group before
/// them where there are several groups, e.g. `1:0-3`.
pub(super) fn logical_processors(processors: &Processors) -> String {
    let mut ranges: Vec<(u16, u8, u8)> = Vec::new();
    for (group, processor) in processors.iter() {
        match ranges.last_mut() {
            Some((g, _, last)) if *g == group && *last + 1 == processor => *last = processor,
            _ => ranges.push((group, processor, processor)),
        }
    }
    let grouped = ranges.iter().any(|(group, ..)| *group > 0);
    ranges
        .iter()
        .map(|(group, first, last)| {
            let range = if first == last {
                first.to_string()
            } else {
                format!("{first}-{last}")
            };
            if grouped {
                format!("{group}:{range}")
            } else {
                range
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}
