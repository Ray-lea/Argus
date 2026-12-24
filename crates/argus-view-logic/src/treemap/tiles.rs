//! What the distribution view draws: one block for each program's row of the
//! process list, and neutral blocks for the rest of the machine, so that the
//! areas add up to the whole.
//!
//! The rows are the ones `model::process_rows` builds for the view, so a block
//! has its row's key, name and members, and the search, the filters and the
//! grouping by user apply to it as they do to the list.

use argus_core::{ProcessRow, Snapshot};

use crate::model::Row;

/// How heavy a block must be, as a share of the heaviest, to be drawn on its
/// own; lighter ones are gathered in one.
const MIN_SHARE: f64 = 0.004;

/// What the blocks are measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// Percent of the machine's processor time, 0–100.
    Cpu,
    /// Private working set, in bytes.
    Memory,
}

impl Metric {
    /// One process's share, nothing for a reading that is not a number.
    fn weight(self, p: &ProcessRow) -> f64 {
        let weight = match self {
            Metric::Cpu => f64::from(p.cpu),
            Metric::Memory => p.private_ws as f64,
        };
        if weight.is_finite() {
            weight.max(0.)
        } else {
            0.
        }
    }
}

/// What a block stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    /// The program of the row at this index.
    Program(usize),
    /// The programs a search or a filter leaves out of the list.
    Filtered,
    /// Memory in use outside the programs' private working sets.
    Unattributed,
    /// Processor time no process used, or memory available.
    Idle,
    /// The blocks too light to draw on their own, and how many processes
    /// they gather.
    Other(usize),
}

/// One block: what it stands for and its share, in the metric's own unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub share: Share,
    pub weight: f64,
}

/// The blocks of `rows` (`model::process_rows`, of the treemap) and of what
/// is left of the machine: programs from the heaviest down, neutral ones last.
pub fn blocks(rows: &[Row], snapshot: &Snapshot, metric: Metric) -> Vec<Block> {
    let mut left_out = vec![true; snapshot.processes.len()];
    let mut programs: Vec<(usize, f64)> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        // Headings gather other rows; a search unfolds the processes and
        // windows it found below the program's own row.
        if row.section.is_some() || row.depth > 0 || row.window().is_some() {
            continue;
        }
        for &member in row.member_indices() {
            if let Some(left_out) = left_out.get_mut(member as usize) {
                *left_out = false;
            }
        }
        let weight: f64 = row.members().map(|p| metric.weight(p)).sum();
        if weight > 0. {
            programs.push((index, weight));
        }
    }
    programs.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| rows[a.0].key.cmp(&rows[b.0].key))
    });
    let mut blocks: Vec<Block> = programs
        .into_iter()
        .map(|(index, weight)| Block {
            share: Share::Program(index),
            weight,
        })
        .collect();
    // What the list leaves out is still in use: without a block of its own it
    // would pass for idle, or stretch the blocks that are left.
    let filtered: f64 = snapshot
        .processes
        .iter()
        .zip(&left_out)
        .filter(|(_, left_out)| **left_out)
        .map(|(p, _)| metric.weight(p))
        .sum();
    blocks.push(Block {
        share: Share::Filtered,
        weight: filtered,
    });

    let (in_use, idle) = match metric {
        Metric::Cpu => (100., None),
        Metric::Memory => {
            let total = snapshot.system.mem_total as f64;
            let available = (snapshot.system.mem_available as f64).min(total);
            (total - available, Some(available))
        }
    };
    let attributed: f64 = blocks.iter().map(|block| block.weight).sum();
    // The processes and the machine are read at slightly different times, so
    // they may claim more than it has: every share shrinks alike.
    if attributed > in_use && (metric == Metric::Cpu || snapshot.system.mem_total > 0) {
        for block in &mut blocks {
            block.weight *= in_use / attributed;
        }
    }
    let rest = (in_use - attributed).max(0.);
    match idle {
        None => blocks.push(Block {
            share: Share::Idle,
            weight: rest,
        }),
        Some(available) => blocks.extend([
            Block {
                share: Share::Unattributed,
                weight: rest,
            },
            Block {
                share: Share::Idle,
                weight: available,
            },
        ]),
    }
    gather_light(blocks, rows)
}

/// Gathers the blocks too light to draw into one: dropping them would hand
/// their area to the others.
fn gather_light(mut blocks: Vec<Block>, rows: &[Row]) -> Vec<Block> {
    let heaviest = blocks.iter().map(|block| block.weight).fold(0., f64::max);
    let (mut weight, mut members) = (0., 0);
    blocks.retain(|block| {
        let light = block.weight < heaviest * MIN_SHARE;
        if light {
            weight += block.weight;
            if let Share::Program(index) = block.share {
                members += rows[index].member_count();
            }
        }
        !light && block.weight > 0.
    });
    if weight > 0. {
        blocks.push(Block {
            share: Share::Other(members),
            weight,
        });
    }
    blocks
}

#[cfg(test)]
mod tests;
