//! Which row of the apps view each process goes under, as Task Manager
//! groups them: a packaged app's processes by the app they run as (its
//! console hosts and WebView2 included); each package's Runtime Broker and
//! services with the package's app, when the package runs just one; another
//! program's WebView2 by its runtime instance; any other process with its
//! live parent when that parent has the same executable name. A program's
//! own tree is one row (a browser and its renderers), while instances started
//! apart are rows of their own, and so is a child of another name.

use std::collections::HashMap;

use argus_core::{ProcessBirthMs, ProcessRow};

use super::{identity, parent_predates};

/// The key of each process's row, in the order of the processes given.
#[derive(Debug, Default, Clone)]
pub struct AppKeys {
    keys: Vec<String>,
}

impl AppKeys {
    pub fn of(processes: &[ProcessRow]) -> Self {
        let mut keys: Vec<Option<String>> = processes.iter().map(own_key).collect();
        // Each package's Runtime Broker has an ID the shell knows no app of:
        // it goes with the package's app, when there is only one to choose.
        let mut package_apps: HashMap<&str, Option<&str>> = HashMap::new();
        for (p, key) in processes.iter().zip(&keys) {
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
            .filter(|(_, p)| p.app_id.is_none() && p.web_view.is_none())
            .filter_map(|(i, p)| {
                let app = (*package_apps.get(p.package.as_deref()?)?)?;
                Some((i, app.to_owned()))
            })
            .collect();
        for (i, key) in package_keys {
            keys[i] = Some(key);
        }
        // Any other process goes with its parent while the parent runs and has
        // the same executable name (in any folder): up the chain to the first
        // with a row of its own, such as a packaged app's, or to the top.
        let by_pid: HashMap<u32, usize> = processes
            .iter()
            .enumerate()
            .map(|(i, p)| (p.pid, i))
            .collect();
        let same_name_parent = |i: usize| {
            let p = &processes[i];
            let &j = by_pid.get(&p.ppid)?;
            let parent = &processes[j];
            (j != i && parent.name.eq_ignore_ascii_case(&p.name) && parent_predates(parent, p))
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
                match same_name_parent(top) {
                    // A PID reused within the chain could make it a loop.
                    Some(j) if !chain.contains(&j) => {
                        if let Some(key) = &keys[j] {
                            break key.clone();
                        }
                        chain.push(j);
                        top = j;
                    }
                    _ => break tree_key(&processes[top]),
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
/// names the row, the app's own executable before its other processes and
/// those only sharing its package (a Runtime Broker, a service started before
/// the app); the earliest-started first.
pub fn lead_order(p: &ProcessRow) -> (bool, bool, ProcessBirthMs) {
    (!p.listed_app, p.app_id.is_none(), p.create_time)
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
            || own_key(process).unwrap_or_else(|| tree_key(process)),
            |i| keys.get(i).to_owned(),
        )
}

/// The key a process has by itself, before the package rule looks at the
/// processes around it; none for one that goes by its parents.
fn own_key(p: &ProcessRow) -> Option<String> {
    if let Some(app) = p.app_id.as_deref() {
        return Some(format!("g:app:{}", app.to_lowercase()));
    }
    if let Some(web) = &p.web_view {
        return Some(format!(
            "g:webview:{}:{}",
            web.browser_pid, web.browser_create_time
        ));
    }
    p.package
        .as_deref()
        .map(|package| format!("g:package:{}", package.to_lowercase()))
}

/// The row of the process at the top of a same-name chain.
fn tree_key(top: &ProcessRow) -> String {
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
    fn a_programs_own_tree_is_one_row_and_instances_started_apart_are_not() {
        let processes = [
            process(10, 1, 1, "browser.exe", json!({})),
            process(11, 10, 2, "browser.exe", json!({})),
            // A grandchild along the chain, from another folder.
            process(
                12,
                11,
                3,
                "BROWSER.EXE",
                json!({"path": "D:/Portable/browser.exe"}),
            ),
            // Another instance, started by something else.
            process(20, 1, 4, "browser.exe", json!({})),
            // A child of another name, and a same-name child under it.
            process(30, 10, 5, "helper.exe", json!({})),
            process(31, 30, 6, "browser.exe", json!({})),
            // Its parent's PID belongs to a later process now.
            process(40, 50, 7, "tool.exe", json!({})),
            process(50, 1, 8, "tool.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], keys[0]);
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], "g:tree:20:4");
        assert_eq!(keys[4], "g:tree:30:5");
        assert_eq!(keys[5], "g:tree:31:6");
        assert_eq!(keys[6], "g:tree:40:7");
        assert_eq!(keys[7], "g:tree:50:8");
        assert_eq!(app_key(&processes, &processes[2]), keys[0]);
    }

    #[test]
    fn a_same_name_child_outside_the_package_goes_with_the_packaged_app() {
        let app = json!({"appId": "Contoso.Chat_abc!App", "package": "Contoso.Chat_1_x64__abc"});
        let processes = [
            process(10, 1, 1, "chat.exe", app.clone()),
            process(11, 10, 2, "chat.exe", app),
            // Started without the package's identity, and its own child.
            process(
                12,
                11,
                3,
                "chat.exe",
                json!({"path": "C:/Users/Example/chat.exe"}),
            ),
            process(13, 12, 4, "chat.exe", json!({})),
            process(14, 12, 5, "shell.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:app:contoso.chat_abc!app");
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], keys[0]);
        assert_eq!(keys[4], "g:tree:14:5");
    }

    #[test]
    fn another_programs_webview_is_a_row_of_its_own_by_runtime_instance() {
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
            process(10, 1, 1, "host.exe", json!({})),
            web(20, 10, 200, 20),
            web(21, 20, 210, 20),
            web(30, 10, 300, 30),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], "g:webview:20:200");
        assert_eq!(keys[2], keys[1]);
        assert_eq!(keys[3], "g:webview:30:300");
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
