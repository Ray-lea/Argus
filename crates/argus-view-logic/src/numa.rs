//! NUMA nodes as Windows reports them: the logical processors of each node,
//! numbered as the performance page numbers them.
//!
//! A node's processors can lie in more than one processor group (a group holds
//! at most 64 logical processors), so a node is the set of its logical
//! processors, not one affinity mask.

use std::collections::BTreeMap;

use argus_core::hardware::CpuInfo;

/// A NUMA node's logical processors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The node number Windows gives it, counting from 0.
    pub node: u16,
    /// Dense logical-processor indexes in `CpuInfo::threads` order.
    pub threads: Vec<usize>,
}

/// The nodes of `cpu` that hold processors, by node number. Only when Windows
/// gave a node for every logical processor: a partial map would leave
/// processors out of every node's load. Empty without a NUMA report, one node
/// on a machine that is not NUMA.
pub fn nodes(cpu: &CpuInfo) -> Vec<Node> {
    let mut by_node: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (index, thread) in cpu.threads.iter().enumerate() {
        let Some(node) = thread.node else {
            return Vec::new();
        };
        by_node.entry(node).or_default().push(index);
    }
    by_node
        .into_iter()
        .map(|(node, threads)| Node { node, threads })
        .collect()
}

/// Whether a per-node view shows anything the machine-wide view does not:
/// more than one node with processors.
pub fn is_numa(cpu: &CpuInfo) -> bool {
    nodes(cpu).len() > 1
}

/// The mean of a node's logical processors' readings, indexed as
/// `CpuInfo::threads`. None until every one of them has a reading (a missing
/// one would make the node read lower than it is), or without processors.
pub fn mean(node: &Node, readings: &[Option<f32>]) -> Option<f32> {
    if node.threads.is_empty() {
        return None;
    }
    let mut sum = 0.;
    for &index in &node.threads {
        sum += readings.get(index).copied().flatten()?;
    }
    Some(sum / node.threads.len() as f32)
}

/// A node's utilization, 0–100: the mean of its logical processors' usage.
pub fn utilization(node: &Node, cores: &[Option<f32>]) -> Option<f32> {
    mean(node, cores)
}

/// The kernel portion of a node's utilization: the mean of its logical
/// processors' kernel shares, each bounded by that processor's usage.
pub fn kernel_share(node: &Node, kernel: &[Option<f32>]) -> Option<f32> {
    mean(node, kernel)
}

#[cfg(test)]
mod tests {
    use super::{is_numa, kernel_share, nodes, utilization};
    use argus_core::hardware::{CpuInfo, CpuThread};

    fn cpu(threads: impl IntoIterator<Item = (u16, u8, Option<u16>)>) -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.threads = threads
            .into_iter()
            .map(|(group, processor, node)| CpuThread {
                group,
                processor,
                node,
                ..Default::default()
            })
            .collect();
        cpu
    }

    /// 72 logical processors in two processor groups: group 0 entirely in node
    /// 0, group 1 in node 1.
    fn two_nodes() -> CpuInfo {
        cpu((0u16..2).flat_map(|group| {
            let count = if group == 0 { 64 } else { 8 };
            (0..count)
                .map(move |processor| (group, processor, Some(if group == 0 { 0 } else { 1 })))
        }))
    }

    #[test]
    fn two_nodes_across_processor_groups_keep_their_own_processors() {
        let cpu = two_nodes();
        let nodes = nodes(&cpu);
        assert!(is_numa(&cpu));
        assert_eq!(
            nodes
                .iter()
                .map(|node| (node.node, node.threads.len()))
                .collect::<Vec<_>>(),
            [(0, 64), (1, 8)]
        );
        // Dense order: the threads of one node are contiguous.
        assert!(nodes[0].threads.iter().eq(&(0..64).collect::<Vec<_>>()));
        assert!(nodes[1].threads.iter().eq(&(64..72).collect::<Vec<_>>()));
        let cores = (0..72)
            .map(|index| Some(if index < 64 { 50. } else { 25. }))
            .collect::<Vec<_>>();
        assert_eq!(utilization(&nodes[0], &cores), Some(50.));
        assert_eq!(utilization(&nodes[1], &cores), Some(25.));
    }

    #[test]
    fn nodes_are_not_split_evenly_but_by_their_processors() {
        // Uneven counts and node numbers other than 0 and 1.
        let cpu = cpu([
            (0, 0, Some(2)),
            (0, 1, Some(2)),
            (0, 2, Some(2)),
            (0, 3, Some(5)),
        ]);
        let nodes = nodes(&cpu);
        assert_eq!(
            nodes
                .iter()
                .map(|node| (node.node, node.threads.clone()))
                .collect::<Vec<_>>(),
            [(2, vec![0, 1, 2]), (5, vec![3])]
        );
        assert!(is_numa(&cpu));
        let cores = [Some(10f32), Some(20.), Some(30.), Some(90.)];
        assert_eq!(utilization(&nodes[0], &cores), Some(20.));
        assert_eq!(utilization(&nodes[1], &cores), Some(90.));
    }

    #[test]
    fn one_node_or_no_map_is_not_numa() {
        let single = cpu((0..8).map(|processor| (0, processor, Some(0))));
        assert_eq!(nodes(&single).len(), 1);
        assert!(!is_numa(&single));
        // Windows reported no node at all.
        let none = cpu((0..8).map(|processor| (0, processor, None)));
        assert!(nodes(&none).is_empty());
        assert!(!is_numa(&none));
        // A partial map leaves a node's load incomplete, so no node view.
        let mut partial = two_nodes();
        partial.threads[70].node = None;
        assert!(nodes(&partial).is_empty());
        assert!(!is_numa(&partial));
    }

    #[test]
    fn a_node_without_every_reading_has_no_utilization() {
        let cpu = cpu([(0, 0, Some(0)), (0, 1, Some(0)), (0, 2, Some(0))]);
        let node = &nodes(&cpu)[0];
        assert_eq!(
            utilization(node, &[Some(40.), Some(60.), Some(50.)]),
            Some(50.)
        );
        assert_eq!(utilization(node, &[Some(40.), None, Some(50.)]), None);
        // A shorter reading list is missing readings, not zeroes.
        assert_eq!(utilization(node, &[Some(40.), Some(60.)]), None);
        assert_eq!(utilization(node, &[]), None);
        // No processors, no figure.
        let empty = super::Node {
            node: 0,
            threads: Vec::new(),
        };
        assert_eq!(utilization(&empty, &[Some(10.)]), None);
    }

    #[test]
    fn a_nodes_kernel_share_is_the_mean_of_its_processors_shares() {
        let cpu = cpu([(0, 0, Some(0)), (0, 1, Some(0)), (0, 2, Some(1))]);
        let nodes = nodes(&cpu);
        let kernel = [Some(5f32), Some(15.), Some(40.)];
        assert_eq!(kernel_share(&nodes[0], &kernel), Some(10.));
        assert_eq!(kernel_share(&nodes[1], &kernel), Some(40.));
        // A processor's missing share leaves the node without one, as its
        // usage does.
        assert_eq!(kernel_share(&nodes[0], &[Some(5.), None, Some(40.)]), None);
    }
}
