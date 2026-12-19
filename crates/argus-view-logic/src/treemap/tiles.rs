//! Which block each process's share is drawn in.
//!
//! The distribution view groups processes **exactly as the process list does**,
//! by `AppKeys`: a program's own tree is one row, instances started apart are
//! rows of their own, and a packaged app's processes follow the app they run
//! as. Keeping one grouping rule means a block is always a row, and pressing a
//! block selects a row that is really there.
//!
//! A block whose members are all too small to draw is merged by the view into
//! one "other" block, so the areas still add up to the whole.

use std::collections::HashMap;

use argus_core::ProcessRow;

use crate::model::{self, AppKeys, UserGroups};

/// One block: the total of the list row it stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// The list row's key, which is also this block's key.
    pub key: String,
    /// The process the block is named and pictured after.
    pub title: String,
    /// The row the block stands for, as the list keys it.
    pub row_key: String,
    /// That row's key when it is a lone process rather than an app group.
    pub instance_key: String,
    /// How many processes the block gathers.
    pub members: usize,
    /// The summed share, in the metric's own unit.
    pub value: f64,
    /// The icon of the process the block is named after.
    pub icon: Option<u32>,
}

/// What the blocks are measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// Percent of one processor's time, 0–100.
    Cpu,
    /// Private working set, in bytes.
    Memory,
}

impl Metric {
    /// One process's share in this metric.
    pub fn weight(self, p: &ProcessRow) -> f64 {
        match self {
            Metric::Cpu => p.cpu as f64,
            Metric::Memory => p.private_ws as f64,
        }
    }

    /// The unit a value is written in, for callers that format it.
    pub fn is_percent(self) -> bool {
        matches!(self, Metric::Cpu)
    }
}

/// Every block of the list, in the order of the processes given.
pub fn tiles(processes: &[ProcessRow], metric: Metric) -> Vec<Tile> {
    tiles_filtered(processes, metric, |_| true, |_| true, None)
}

/// The same, narrowed twice:
///
/// - `visible` is the list's visibility rule (e.g. Hide system processes). It
///   also decides the row a block stands for: a group whose hidden members are
///   gone is a singleton to the list, so it must be one here too.
/// - `keep` is the page's search, applied after the visibility count so a
///   matched member of a visible group keeps the group's row key.
pub fn tiles_filtered(
    processes: &[ProcessRow],
    metric: Metric,
    visible: impl Fn(&ProcessRow) -> bool,
    keep: impl Fn(&ProcessRow) -> bool,
    users: Option<&UserGroups>,
) -> Vec<Tile> {
    // One pass over the whole list: a row's key can depend on the processes
    // around it (a packaged app's Runtime Broker, a parent that shares its
    // executable name), so the keys are worked out together.
    let keys = AppKeys::of(processes);
    // The row key the list gives this process's group: the app's, or the
    // user-scoped one when the list groups by user — then each user's app is
    // a row of its own, and so must each block be.
    let group_key = |at: usize| match users {
        Some(users) => model::scoped_key(keys.get(at), users.id_of(&processes[at])),
        None => keys.get(at).to_owned(),
    };
    // How many processes each row has before the search narrows the blocks: a
    // group of two with one member matching is still a group to the list, so
    // its row key stays the group's, not the matched member's identity.
    let mut full_members: HashMap<String, usize> = HashMap::new();
    for (at, p) in processes.iter().enumerate() {
        if visible(p) {
            *full_members.entry(group_key(at)).or_default() += 1;
        }
    }
    let mut by_key: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();

    for (at, p) in processes.iter().enumerate() {
        if !visible(p) || !keep(p) {
            continue;
        }
        let key = group_key(at);
        match index.get(&key) {
            Some(&slot) => by_key[slot].1.push(at),
            None => {
                index.insert(key.clone(), by_key.len());
                by_key.push((key, vec![at]));
            }
        }
    }

    let mut tiles: Vec<Tile> = by_key
        .into_iter()
        .filter_map(|(key, members)| {
            let value: f64 = members
                .iter()
                .map(|&at| metric.weight(&processes[at]))
                .sum();
            // NaN weigh nothing here either.
            if value <= 0.0 || value.is_nan() {
                return None;
            }
            // The heaviest process names and pictures the block, the way the
            // list names its row after the earliest one; either reads as the
            // program itself.
            let lead_at = members.iter().copied().max_by(|&a, &b| {
                metric
                    .weight(&processes[a])
                    .total_cmp(&metric.weight(&processes[b]))
            })?;
            let lead = &processes[lead_at];
            let row_key = if full_members.get(key.as_str()) == Some(&1) {
                model::identity(lead)
            } else {
                key.clone()
            };
            Some(Tile {
                key,
                title: title_of(lead),
                row_key,
                instance_key: model::identity(lead),
                members: members.len(),
                value,
                icon: lead.icon,
            })
        })
        .collect();

    tiles.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    tiles
}

/// The name a block is titled with: the program's name without the extension,
/// or the image name alone when there is nothing to trim.
fn title_of(p: &ProcessRow) -> String {
    let name: &str = &p.name;
    match name.strip_suffix(".exe") {
        Some(stem) if !stem.is_empty() => stem.to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests;
