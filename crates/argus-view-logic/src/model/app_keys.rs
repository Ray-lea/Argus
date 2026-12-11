//! Which row of the apps view each process goes under, as Task Manager
//! groups them: a packaged app's processes by the app they run as (its
//! console hosts and WebView2 included); each package's Runtime Broker with
//! the package's app, when the package runs just one; another app's WebView2
//! with the program that started it; other programs by their executable.

use std::collections::HashMap;

use argus_core::{ProcessBirthMs, ProcessRow};

use super::{identity, normalized_image_path, parent_predates, shared_host};

/// The key of each process's row, in the order of the processes given.
#[derive(Debug, Default, Clone)]
pub struct AppKeys {
    keys: Vec<String>,
}

impl AppKeys {
    pub fn of(processes: &[ProcessRow]) -> Self {
        let mut keys: Vec<String> = processes.iter().map(own_key).collect();
        // Each package's Runtime Broker has an ID the shell knows no app of:
        // it goes with the package's app, when there is only one to choose.
        let mut package_apps: HashMap<&str, Option<&str>> = HashMap::new();
        for (p, key) in processes.iter().zip(&keys) {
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
            keys[i] = key;
        }
        // Another app's WebView2 goes with the program that started its
        // browser process; one the runtime could not trace keeps its own row.
        let by_pid: HashMap<u32, usize> = processes
            .iter()
            .enumerate()
            .map(|(i, p)| (p.pid, i))
            .collect();
        for i in 0..processes.len() {
            let p = &processes[i];
            let Some(web) = p.web_view.as_deref().filter(|_| p.app_id.is_none()) else {
                continue;
            };
            let host = by_pid
                .get(&web.browser_pid)
                .map(|&b| &processes[b])
                .filter(|browser| browser.create_time == web.browser_create_time)
                .and_then(|browser| {
                    let &h = by_pid.get(&browser.ppid)?;
                    let host = &processes[h];
                    (host.pid != browser.pid
                        && host.web_view.is_none()
                        && parent_predates(host, browser)
                        && web
                            .host_name
                            .as_deref()
                            .is_none_or(|name| host.name.eq_ignore_ascii_case(name)))
                    .then_some(h)
                });
            if let Some(h) = host {
                keys[i] = keys[h].clone();
            }
        }
        Self { keys }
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
        .map_or_else(|| own_key(process), |i| keys.get(i).to_owned())
}

/// The key a process has by itself, before the package and WebView2 rules
/// look at the processes around it.
fn own_key(p: &ProcessRow) -> String {
    if let Some(app) = p.app_id.as_deref() {
        return format!("g:app:{}", app.to_lowercase());
    }
    if let Some(web) = &p.web_view {
        return format!("g:webview:{}:{}", web.browser_pid, web.browser_create_time);
    }
    if let Some(package) = p.package.as_deref() {
        return format!("g:package:{}", package.to_lowercase());
    }
    let path = p.path.as_deref().unwrap_or("");
    if path.is_empty() || shared_host(&p.name) {
        return format!("g:instance:{}", identity(p));
    }
    format!("g:image:{}", normalized_image_path(path))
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
        // The same executable outside the package goes by its path.
        assert_eq!(keys[3], r"g:image:c:\examples\notes.exe");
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
    fn a_webview_goes_with_the_program_that_started_it() {
        let web = |pid, ppid, created, host: &str| {
            process(
                pid,
                ppid,
                created,
                "msedgewebview2.exe",
                json!({"webView": {"browserPid": 20, "browserCreateTime": 2, "hostName": host, "role": "renderer"}}),
            )
        };
        let processes = [
            process(10, 1, 1, "host.exe", json!({})),
            web(20, 10, 2, "host.exe"),
            web(21, 20, 3, "host.exe"),
            process(30, 1, 4, "host.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], r"g:image:c:\examples\host.exe");
        assert_eq!(keys[1], keys[0]);
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], keys[0]);
        assert_eq!(app_key(&processes, &processes[2]), keys[0]);
    }

    #[test]
    fn a_webview_whose_host_is_gone_keeps_a_row_of_its_own() {
        let web = |pid, ppid, created, host: &str| {
            process(
                pid,
                ppid,
                created,
                "msedgewebview2.exe",
                json!({"webView": {"browserPid": 20, "browserCreateTime": 2, "hostName": host, "role": "renderer"}}),
            )
        };
        // The parent's PID now belongs to a later process; then to one by
        // another name than the runtime saw.
        for host in [
            process(10, 1, 5, "host.exe", json!({})),
            process(10, 1, 1, "other.exe", json!({})),
        ] {
            let processes = [host, web(20, 10, 2, "host.exe"), web(21, 20, 3, "host.exe")];
            let keys = keys(&processes);
            assert_eq!(keys[1], "g:webview:20:2");
            assert_eq!(keys[2], keys[1]);
        }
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
