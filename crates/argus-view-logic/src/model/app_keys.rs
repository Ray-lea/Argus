//! Which row of the apps view each process goes under, following Windows 11
//! Task Manager's `SemanticAggregationManager`:
//! - Core Windows system hosts (`ProcessRow::windows_core`: `explorer.exe`,
//!   `svchost.exe`, `services.exe`, `conhost.exe`, `WerFault.exe`, critical
//!   and kernel processes) neither merge into a parent nor absorb children,
//!   unless they carry a package app identity of their own.
//! - A packaged app's processes group by the app they run as (its console
//!   hosts and WebView2 included); each package's Runtime Broker and services
//!   join the package's app when the package runs just one.
//! - Any other non-`windows_core` process merges up its live parent chain
//!   while the parent predates it, is not `windows_core`, and either shares
//!   the same executable name or the child does not own an app entry of its
//!   own (`!child.in_apps()`). Headless helpers, renderers and embedded
//!   WebView2 trees fold into their host app, whereas an app with a taskbar
//!   window launched by another program detaches into its own row.
//! - An orphaned WebView2 tree (or one started directly by a `windows_core`
//!   host such as `explorer.exe`) falls back to grouping by its WebView2
//!   runtime instance.

use std::collections::HashMap;

use argus_core::{ProcessBirthMs, ProcessRow};

use super::{identity, parent_predates, same_executable_name};

/// The key of each process's row, in the order of the processes given.
#[derive(Debug, Default, Clone)]
pub struct AppKeys {
    keys: Vec<String>,
}

impl AppKeys {
    pub fn of(processes: &[ProcessRow]) -> Self {
        Self::of_shown(processes, |_| true)
    }

    pub(crate) fn of_shown(
        processes: &[ProcessRow],
        mut shown: impl FnMut(&ProcessRow) -> bool,
    ) -> Self {
        let visible: Vec<bool> = processes.iter().map(&mut shown).collect();
        let mut keys: Vec<Option<String>> = processes.iter().map(own_key).collect();
        // Each package's Runtime Broker has an ID the shell knows no app of:
        // it goes with the package's app, when there is only one to choose.
        let mut package_apps: HashMap<&str, Option<&str>> = HashMap::new();
        for ((p, key), &is_shown) in processes.iter().zip(&keys).zip(&visible) {
            if !is_shown {
                continue;
            }
            let Some(key) = key else { continue };
            if let (Some(package), Some(_)) = (p.package.as_deref(), p.app_id.as_deref()) {
                package_apps
                    .entry(package)
                    .and_modify(|app| {
                        if *app != Some(key.as_str()) {
                            *app = None;
                        }
                    })
                    .or_insert(Some(key.as_str()));
            }
        }
        let package_keys: Vec<(usize, String)> = processes
            .iter()
            .enumerate()
            .filter(|&(i, p)| visible[i] && p.app_id.is_none())
            .filter_map(|(i, p)| {
                let app = (*package_apps.get(p.package.as_deref()?)?)?;
                Some((i, app.to_owned()))
            })
            .collect();
        for (i, key) in package_keys {
            keys[i] = Some(key);
        }
        // Any remaining process goes with its live non-`windows_core` parent
        // when they share an executable name or the child has no app window
        // of its own: up the chain to the first ancestor with a key (such as
        // a packaged app's) or to the root of the tree.
        let mut by_pid: HashMap<u32, usize> = HashMap::with_capacity(processes.len());
        for (i, p) in processes.iter().enumerate() {
            if !visible[i] || p.pid == 0 || p.pid == 4 {
                continue;
            }
            by_pid
                .entry(p.pid)
                .and_modify(|prev| {
                    if processes[*prev].stale && !p.stale {
                        *prev = i;
                    }
                })
                .or_insert(i);
        }
        let parent_of = |i: usize| {
            let p = &processes[i];
            if !visible[i] || p.pid == 0 || p.ppid == 0 || p.windows_core {
                return None;
            }
            let &j = by_pid.get(&p.ppid)?;
            let parent = &processes[j];
            (j != i
                && !parent.windows_core
                && parent_predates(parent, p)
                && (same_executable_name(&parent.name, &p.name) || !p.in_apps()))
            .then_some(j)
        };
        let mut chain = Vec::new();
        for i in 0..processes.len() {
            if keys[i].is_some() {
                continue;
            }
            chain.clear();
            chain.push(i);
            let mut top = i;
            let key = loop {
                match parent_of(top) {
                    // A PID reused within the chain could make it a loop.
                    Some(j) if !chain.contains(&j) => {
                        if let Some(key) = &keys[j] {
                            break key.clone();
                        }
                        chain.push(j);
                        top = j;
                    }
                    _ => break root_key(&processes[top]),
                }
            };
            for &k in &chain[1..] {
                keys[k] = Some(key.clone());
            }
            keys[i] = Some(key);
        }
        Self {
            keys: keys.into_iter().map(Option::unwrap_or_default).collect(),
        }
    }

    /// The key of the `index`th process's row.
    pub fn get(&self, index: usize) -> &str {
        self.keys.get(index).map_or("", String::as_str)
    }

    /// The processes of the row `key`.
    pub fn members<'p>(
        &self,
        processes: &'p [ProcessRow],
        key: &str,
    ) -> impl Iterator<Item = &'p ProcessRow> {
        processes
            .iter()
            .zip(&self.keys)
            .filter(move |(_, own)| *own == key)
            .map(|(p, _)| p)
    }
}

/// Orders an app row's members: first the one that stands for the app and
/// names the row (Start-listed packaged executable, then window-owning app
/// process, non-WebView before embedded WebView2, packaged app before
/// package-only broker or service); the earliest-started first.
pub fn lead_order(p: &ProcessRow) -> (bool, bool, bool, bool, ProcessBirthMs) {
    (
        !p.listed_app,
        !p.in_apps(),
        p.web_view.is_some(),
        p.app_id.is_none(),
        p.create_time,
    )
}

/// The key of the row `process` (one of `processes`) goes under.
pub fn app_key(processes: &[ProcessRow], process: &ProcessRow) -> String {
    let keys = AppKeys::of(processes);
    processes
        .iter()
        .position(|p| std::ptr::eq(p, process))
        .or_else(|| {
            let id = identity(process);
            processes.iter().position(|p| identity(p) == id)
        })
        .map_or_else(
            || own_key(process).unwrap_or_else(|| root_key(process)),
            |i| keys.get(i).to_owned(),
        )
}

/// The key a process has by itself, before the package and ancestry rules
/// look at the processes around it; none for one that goes by its parents.
fn own_key(p: &ProcessRow) -> Option<String> {
    if let Some(app) = p.app_id.as_deref() {
        return Some(format!("g:app:{}", app.to_lowercase()));
    }
    p.package
        .as_deref()
        .map(|package| format!("g:package:{}", package.to_lowercase()))
}

/// The row of the process at the top of an ancestry chain; an orphaned or
/// system-hosted WebView2 process groups by its WebView2 runtime instance.
fn root_key(top: &ProcessRow) -> String {
    if let Some(web) = &top.web_view {
        return format!("g:webview:{}:{}", web.browser_pid, web.browser_create_time);
    }
    match top.instance_key.as_deref() {
        Some(key) => format!("g:tree:{key}"),
        None => format!("g:tree:{}", identity(top)),
    }
}

#[cfg(test)]
mod tests {
    use argus_core::ProcessRow;
    use serde_json::{Value, json};

    use super::{AppKeys, app_key};

    fn process(pid: u32, ppid: u32, created: i64, name: &str, extra: Value) -> ProcessRow {
        let mut row = json!({
            "pid": pid,
            "ppid": ppid,
            "createTime": created,
            "name": name,
            "path": format!("C:/Examples/{name}"),
        });
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(row).unwrap()
    }

    fn keys(processes: &[ProcessRow]) -> Vec<String> {
        let keys = AppKeys::of(processes);
        (0..processes.len())
            .map(|i| keys.get(i).to_owned())
            .collect()
    }

    const PACKAGE: &str = "Contoso.Notes_1.0.0.0_x64__abc";

    #[test]
    fn a_packaged_apps_processes_go_by_the_app_not_the_executable() {
        let app = json!({"appId": "Contoso.Notes_abc!App", "package": PACKAGE});
        let other = json!({"appId": "Contoso.Notes_abc!Sync", "package": PACKAGE});
        let processes = [
            process(10, 1, 1, "notes.exe", app.clone()),
            process(11, 10, 2, "console.exe", app),
            process(12, 1, 3, "sync.exe", other),
            process(13, 1, 4, "notes.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:app:contoso.notes_abc!app");
        assert_eq!(keys[1], keys[0]);
        // Another app of the same package keeps its own row.
        assert_eq!(keys[2], "g:app:contoso.notes_abc!sync");
        // The same executable started apart from the app is a row of its own.
        assert_eq!(keys[3], "g:tree:13:4");
    }

    #[test]
    fn a_runtime_broker_goes_with_its_packages_only_app() {
        let broker = |pid, package: &str| {
            process(
                pid,
                1,
                i64::from(pid),
                "RuntimeBroker.exe",
                json!({"package": package}),
            )
        };
        let processes = [
            process(
                10,
                1,
                1,
                "shell.exe",
                json!({"appId": "Contoso.Shell_abc!App", "package": "Contoso.Shell_1_x64__abc"}),
            ),
            broker(11, "Contoso.Shell_1_x64__abc"),
            process(
                20,
                1,
                2,
                "search.exe",
                json!({"appId": "Contoso.Client_abc!Search", "package": "Contoso.Client_1_x64__abc"}),
            ),
            process(
                21,
                1,
                3,
                "input.exe",
                json!({"appId": "Contoso.Client_abc!Input", "package": "Contoso.Client_1_x64__abc"}),
            ),
            broker(22, "Contoso.Client_1_x64__abc"),
            broker(30, "Contoso.Idle_1_x64__abc"),
            broker(31, "Contoso.Idle_1_x64__abc"),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[1], keys[0]);
        // Two apps to choose from: the broker keeps its package's row.
        assert_eq!(keys[4], "g:package:contoso.client_1_x64__abc");
        // So does one of a package with no app running, with its siblings.
        assert_eq!(keys[5], "g:package:contoso.idle_1_x64__abc");
        assert_eq!(keys[6], keys[5]);
    }

    #[test]
    fn a_programs_headless_tree_merges_while_a_windowed_child_of_another_name_detaches() {
        let processes = [
            process(10, 1, 1, "browser.exe", json!({"appWindow": true})),
            process(11, 10, 2, "browser.exe", json!({})),
            // A same-name descendant stays in the row even when it owns a window.
            process(
                12,
                11,
                3,
                "BROWSER.EXE",
                json!({"path": "D:/Portable/browser.exe", "appWindow": true}),
            ),
            // Another instance, started by something else.
            process(20, 1, 4, "browser.exe", json!({})),
            // A headless child of another name, and its worker, fold into the parent.
            process(30, 10, 5, "helper.exe", json!({})),
            process(31, 30, 6, "worker.exe", json!({})),
            // A different executable with an app window detaches, taking its own helper.
            process(35, 10, 7, "client.exe", json!({"appWindow": true})),
            process(36, 35, 8, "crashpad_handler.exe", json!({})),
            // Its parent's PID belongs to a later process now.
            process(40, 50, 9, "tool.exe", json!({})),
            process(50, 1, 10, "tool.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], keys[0]);
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], "g:tree:20:4");
        assert_eq!(keys[4], keys[0]);
        assert_eq!(keys[5], keys[0]);
        assert_eq!(keys[6], "g:tree:35:7");
        assert_eq!(keys[7], keys[6]);
        assert_eq!(keys[8], "g:tree:40:9");
        assert_eq!(keys[9], "g:tree:50:10");
        assert_eq!(app_key(&processes, &processes[5]), keys[0]);
    }

    #[test]
    fn windows_core_hosts_neither_absorb_children_nor_merge_into_parents() {
        let core = json!({"windowsCore": true});
        let processes = [
            process(
                10,
                1,
                1,
                "explorer.exe",
                json!({"windowsCore": true, "appWindow": true}),
            ),
            process(11, 10, 2, "editor.exe", json!({"appWindow": true})),
            process(12, 10, 3, "daemon.exe", json!({})),
            process(13, 11, 4, "conhost.exe", core.clone()),
            process(20, 1, 1, "services.exe", core),
            process(21, 20, 2, "central-service.exe", json!({})),
            process(22, 21, 3, "agent-service.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], "g:tree:11:2");
        assert_eq!(keys[2], "g:tree:12:3");
        // Console host stays under Windows processes instead of joining the editor.
        assert_eq!(keys[3], "g:tree:13:4");
        // Service tree merges under its own root below services.exe.
        assert_eq!(keys[4], "g:tree:20:1");
        assert_eq!(keys[5], "g:tree:21:2");
        assert_eq!(keys[6], keys[5]);
    }

    #[test]
    fn unpackaged_children_join_a_packaged_app_unless_windowed_or_core() {
        let app = json!({"appId": "Contoso.Chat_abc!App", "package": "Contoso.Chat_1_x64__abc"});
        let processes = [
            process(10, 1, 1, "chat.exe", app.clone()),
            process(11, 10, 2, "chat.exe", app),
            // Breakaway child without package identity, and its headless worker.
            process(
                12,
                10,
                3,
                "node.exe",
                json!({"path": "C:/Program Files/nodejs/node.exe"}),
            ),
            process(13, 12, 4, "worker.exe", json!({})),
            process(14, 12, 5, "conhost.exe", json!({"windowsCore": true})),
            process(15, 12, 6, "viewer.exe", json!({"appWindow": true})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:app:contoso.chat_abc!app");
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], keys[0]);
        assert_eq!(keys[4], "g:tree:14:5");
        assert_eq!(keys[5], "g:tree:15:6");
    }

    #[test]
    fn webview_folds_into_a_live_host_and_groups_by_runtime_when_orphaned() {
        let web = |pid, ppid, created, browser| {
            process(
                pid,
                ppid,
                created,
                "msedgewebview2.exe",
                json!({"webView": {"browserPid": browser, "browserCreateTime": browser * 10, "hostName": "host.exe", "role": "renderer"}}),
            )
        };
        let processes = [
            process(10, 1, 1, "host.exe", json!({"appWindow": true})),
            web(20, 10, 200, 20),
            web(21, 20, 210, 20),
            // Started under Explorer (`windows_core`): keeps its own WebView2 row.
            process(30, 1, 1, "explorer.exe", json!({"windowsCore": true})),
            web(31, 30, 310, 31),
            web(32, 31, 320, 31),
            // Host process already exited: orphaned runtime shares one WebView2 row.
            web(40, 999, 400, 40),
            web(41, 40, 410, 40),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], keys[0]);
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[4], "g:webview:31:310");
        assert_eq!(keys[5], keys[4]);
        assert_eq!(keys[6], "g:webview:40:400");
        assert_eq!(keys[7], keys[6]);
    }

    #[test]
    fn a_packaged_hosts_webview_goes_by_the_app_it_runs_as() {
        let app =
            json!({"appId": "Contoso.Search_abc!App", "package": "Contoso.Search_1_x64__abc"});
        let mut webview = app.clone();
        webview["webView"] = json!({"browserPid": 99, "browserCreateTime": 9, "role": "gpu"});
        let processes = [
            process(10, 1, 1, "search.exe", app),
            process(11, 10, 2, "msedgewebview2.exe", webview),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[1], keys[0]);
    }
}
