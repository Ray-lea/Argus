//! TCP connections, listening ports and UDP endpoints, with the processes
//! they belong to.

use std::collections::{BTreeMap, HashMap};

use argus_core::connections::Connection;
use serde_json::{Value, json};

use super::{Refused, Sources};
use crate::automation::protocol::ConnectionFilter;

pub(super) fn connections(
    sources: &dyn Sources,
    filter: &ConnectionFilter,
    limit: usize,
) -> Result<Value, Refused> {
    // Names come from the sample; a process it does not list yet has none.
    let snapshot = sources.snapshot();
    let names: HashMap<u32, &str> = snapshot
        .iter()
        .flat_map(|snapshot| &snapshot.processes)
        .map(|p| (p.pid, &*p.name))
        .collect();
    // Windows gives the connections nobody owns any more to PID 0.
    let name = |pid: u32| names.get(&pid).copied().filter(|_| pid != 0);
    let wanted = filter
        .name
        .as_deref()
        .map(str::to_lowercase)
        .filter(|n| !n.is_empty());
    let all = sources.connections();
    let mut chosen: Vec<&Connection> = all
        .iter()
        .filter(|c| filter.pid.is_none_or(|pid| c.pid == pid))
        .filter(|c| {
            filter
                .port
                .is_none_or(|port| c.local_port == port || c.remote_port == Some(port))
        })
        .filter(|c| filter.state.is_none() || c.state == filter.state.as_deref())
        .filter(|c| {
            wanted
                .as_deref()
                .is_none_or(|n| name(c.pid).is_some_and(|name| name.to_lowercase().contains(n)))
        })
        .collect();
    chosen.sort_by_cached_key(|c| {
        (
            name(c.pid).is_none(),
            name(c.pid).map(str::to_lowercase),
            c.pid,
            c.protocol,
            c.local_port,
            c.remote_port,
        )
    });
    let mut states: BTreeMap<&str, usize> = BTreeMap::new();
    for state in chosen.iter().filter_map(|c| c.state) {
        *states.entry(state).or_default() += 1;
    }
    let shown: Vec<Value> = chosen
        .iter()
        .take(limit)
        .map(|c| {
            json!({
                "protocol": c.protocol,
                "state": c.state,
                "localAddress": c.local_address,
                "localPort": c.local_port,
                "remoteAddress": c.remote_address,
                "remotePort": c.remote_port,
                "pid": (c.pid != 0).then_some(c.pid),
                "process": name(c.pid),
            })
        })
        .collect();
    Ok(json!({
        "total": all.len(),
        "matched": chosen.len(),
        "shown": shown.len(),
        "tcpStates": states,
        "connections": shown,
    }))
}
