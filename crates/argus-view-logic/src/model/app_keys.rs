//! Which row of the apps view each process goes under, following Windows 11
//! Task Manager's `SemanticAggregationManager` precedence:
//! - Stage 1 (FixedRules, Rank 0): fixed non-aggregatable system hosts
//!   (`ProcessRow::is_non_aggregatable`: `explorer.exe`, `svchost.exe`,
//!   `services.exe`, `conhost.exe`, `WerFault.exe`, critical system paths and
//!   kernel processes) neither merge into a parent nor absorb children, even
//!   when they inherit a package identity.
//! - Stage 3 (PWA, Rank 2): browser PWA helpers (`pwahelper.exe`) become
//!   top-level app roots that stay separate from their parent browser/package
//!   while still absorbing their own headless children.
//! - Stage 4 (PackageIdentity, Rank 3): packaged app processes (excluding
//!   MSIX `Notepad.exe`, which stays split per instance as in Task Manager)
//!   group by `PackageFamilyName` when the package manifest lists at most one
//!   Start-visible app (`package_apps <= 1`), folding Runtime Broker,
//!   `backgroundTaskHost.exe`, `backgroundTransferHost.exe` and packaged
//!   services into the same row; multi-app packages (`package_apps > 1`) group
//!   each app by its `AUMID` without pulling shared brokers into a single app.
//!   When the manifest count is not yet known, processes fall back to grouping
//!   by `AUMID` and folding `app_id: None` brokers only when one app is running.
//! - Stage 5 (Ancestry, Rank 4): any remaining process merges up its live
//!   parent chain while the parent predates it, is not fixed-isolated, and
//!   either shares the same executable name or the child does not own an app
//!   entry of its own (`!child.in_apps()`). Headless helpers, renderers and
//!   embedded WebView2 trees fold into their host app, whereas an app with a
//!   taskbar window launched by another program detaches into its own row.
//! - Stage 6 (DefaultRoot, Rank 5): an orphaned WebView2 tree (or one started
//!   directly by a fixed-isolated host such as `explorer.exe`) falls back to
//!   grouping by its WebView2 runtime instance; everything else roots on itself.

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
        let mut keys: Vec<Option<String>> = vec![None; processes.len()];
        let mut families: Vec<Option<String>> = vec![None; processes.len()];

        // Stage 1 (Rank 0): fixed non-aggregatable system hosts beat every
        // other rule, including package identity (e.g. a packaged app's
        // `conhost.exe` or `WerFault.exe` stays isolated).
        // Stage 3 (Rank 2): PWA helpers root on themselves before package or
        // ancestry rules, while still acting as parents for their own children.
        for (i, p) in processes.iter().enumerate() {
            if p.is_non_aggregatable() {
                keys[i] = Some(tree_key(p));
            } else if p.is_pwa_helper() {
                keys[i] = Some(root_key(p));
            } else if !is_excluded_from_package_grouping(p) {
                families[i] = package_family_of(p);
            }
        }

        // Stage 4 (Rank 3): package identity grouping.
        // Gather each family's manifest Start-listed app count (`package_apps`)
        // and, for families whose manifest is not yet resolved, whether a sole
        // running `app_id` is present so `app_id: None` brokers can still join.
        let mut family_apps: HashMap<&str, u16> = HashMap::new();
        for (i, p) in processes.iter().enumerate() {
            if !visible[i] {
                continue;
            }
            if let (Some(family), Some(count)) = (families[i].as_deref(), p.package_apps) {
                family_apps
                    .entry(family)
                    .and_modify(|prev| *prev = (*prev).max(count))
                    .or_insert(count);
            }
        }

        let mut sole_running_app: HashMap<&str, Option<String>> = HashMap::new();
        for (i, p) in processes.iter().enumerate() {
            if !visible[i] {
                continue;
            }
            let Some(family) = families[i].as_deref() else {
                continue;
            };
            if family_apps.contains_key(family) {
                continue;
            }
            let Some(app) = p.app_id.as_deref() else {
                continue;
            };
            let app_key = format!("g:app:{}", app.to_lowercase());
            sole_running_app
                .entry(family)
                .and_modify(|slot| {
                    if slot.as_deref() != Some(app_key.as_str()) {
                        *slot = None;
                    }
                })
                .or_insert(Some(app_key));
        }

        for (i, p) in processes.iter().enumerate() {
            if keys[i].is_some() || is_excluded_from_package_grouping(p) {
                continue;
            }
            if let Some(family) = families[i].as_deref() {
                let count = family_apps.get(family).copied().or(p.package_apps);
                keys[i] = Some(match count {
                    // Single-app (or headless) package: unify the entire package
                    // family under PackageFamilyName (matches Task Manager's
                    // `appCount <= 1` rule).
                    Some(n) if n <= 1 => format!("g:pfn:{family}"),
                    // Multi-app package: keep each AUMID separate and never fold
                    // shared `app_id: None` brokers/services into one app.
                    Some(_) => match p.app_id.as_deref() {
                        Some(app) => format!("g:app:{}", app.to_lowercase()),
                        None => format!("g:package:{family}"),
                    },
                    // Manifest app count not yet resolved (or legacy snapshot):
                    // group known apps by AUMID and fold `app_id: None` brokers
                    // only when a single app of that family is currently running.
                    None => match p.app_id.as_deref() {
                        Some(app) => format!("g:app:{}", app.to_lowercase()),
                        None if visible[i] => sole_running_app
                            .get(family)
                            .and_then(|slot| slot.clone())
                            .unwrap_or_else(|| format!("g:package:{family}")),
                        None => format!("g:package:{family}"),
                    },
                });
            } else if let Some(app) = p.app_id.as_deref() {
                keys[i] = Some(format!("g:app:{}", app.to_lowercase()));
            }
        }

        // Stage 5 (Rank 4): any remaining process goes with its live
        // non-fixed-isolated parent when they share an executable name or the
        // child has no app entry of its own: up the chain to the first ancestor
        // with a key (such as a PWA or packaged app) or to the root of the tree.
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
            if !visible[i] || p.pid == 0 || p.ppid == 0 || p.is_non_aggregatable() {
                return None;
            }
            let &j = by_pid.get(&p.ppid)?;
            let parent = &processes[j];
            (j != i
                && !parent.is_non_aggregatable()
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
/// process, non-WebView before embedded WebView2, real app executable before
/// package brokers such as Runtime Broker / Background Task Host, packaged app
/// before package-only service); the earliest-started first.
pub fn lead_order(p: &ProcessRow) -> (bool, bool, bool, bool, bool, ProcessBirthMs) {
    (
        !p.listed_app,
        !p.in_apps(),
        p.web_view.is_some(),
        is_package_broker(&p.name),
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
        .map_or_else(|| standalone_key(process), |i| keys.get(i).to_owned())
}

fn standalone_key(p: &ProcessRow) -> String {
    if p.is_non_aggregatable() {
        return tree_key(p);
    }
    if p.is_pwa_helper() || is_excluded_from_package_grouping(p) {
        return root_key(p);
    }
    if let Some(family) = package_family_of(p) {
        return match p.package_apps {
            Some(n) if n <= 1 => format!("g:pfn:{family}"),
            _ => match p.app_id.as_deref() {
                Some(app) => format!("g:app:{}", app.to_lowercase()),
                None => format!("g:package:{family}"),
            },
        };
    }
    if let Some(app) = p.app_id.as_deref() {
        return format!("g:app:{}", app.to_lowercase());
    }
    root_key(p)
}

fn is_excluded_from_package_grouping(p: &ProcessRow) -> bool {
    // Task Manager's `AggregateEntitiesByPackageIdentity` explicitly skips
    // `Notepad.exe` so multiple MSIX Notepad instances stay separate rows.
    p.name.eq_ignore_ascii_case("notepad.exe")
}

fn is_package_broker(name: &str) -> bool {
    name.eq_ignore_ascii_case("runtimebroker.exe")
        || name.eq_ignore_ascii_case("backgroundtaskhost.exe")
        || name.eq_ignore_ascii_case("backgroundtransferhost.exe")
}

/// Derives the lowercase `PackageFamilyName` (`Name_PublisherId`) from a
/// `PackageFullName` (`Name_Version_Arch_ResourceId_PublisherId`) or an
/// already-shortened family name.
fn package_family_name(full_name: &str) -> String {
    match full_name.split_once('_') {
        Some((name, rest)) if !name.is_empty() => {
            let publisher = rest.rsplit_once('_').map_or(rest, |(_, tail)| tail);
            if !publisher.is_empty() {
                return format!("{name}_{publisher}").to_lowercase();
            }
            full_name.to_lowercase()
        }
        _ => full_name.to_lowercase(),
    }
}

fn package_family_of(p: &ProcessRow) -> Option<String> {
    if let Some(package) = p.package.as_deref() {
        return Some(package_family_name(package));
    }
    p.app_id
        .as_deref()
        .and_then(|aumid| aumid.split_once('!'))
        .map(|(pfn, _)| pfn.to_lowercase())
}

fn tree_key(top: &ProcessRow) -> String {
    match top.instance_key.as_deref() {
        Some(key) => format!("g:tree:{key}"),
        None => format!("g:tree:{}", identity(top)),
    }
}

/// The row of the process at the top of an ancestry chain; an orphaned or
/// system-hosted WebView2 process groups by its WebView2 runtime instance.
fn root_key(top: &ProcessRow) -> String {
    if let Some(web) = &top.web_view {
        return format!("g:webview:{}:{}", web.browser_pid, web.browser_create_time);
    }
    tree_key(top)
}

#[cfg(test)]
mod tests {
    use argus_core::ProcessRow;
    use serde_json::{Value, json};

    use super::{AppKeys, app_key, lead_order};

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
    fn single_app_packages_unify_by_family_while_multi_app_packages_split_by_aumid() {
        let single_x64 = "Contoso.Notes_1.0.0.0_x64__8wekyb3d8bbwe";
        let single_x86 = "Contoso.Notes_1.0.0.0_x86__8wekyb3d8bbwe";
        let multi_pkg = "Contoso.Suite_2.0.0.0_x64__8wekyb3d8bbwe";
        let processes = [
            // Single-app package (`packageApps: 1`): main app, Runtime Broker
            // (even before its synthetic AUMID is cleared), background task
            // host without AUMID, and cross-arch helper all merge under PFN.
            process(
                10,
                1,
                1,
                "notes.exe",
                json!({
                    "appId": "Contoso.Notes_8wekyb3d8bbwe!App",
                    "package": single_x64,
                    "packageApps": 1,
                    "listedApp": true,
                }),
            ),
            process(
                11,
                1,
                2,
                "RuntimeBroker.exe",
                json!({
                    "appId": "Contoso.Notes_8wekyb3d8bbwe!RuntimeBroker07D4",
                    "package": single_x64,
                }),
            ),
            process(
                12,
                1,
                0,
                "backgroundTaskHost.exe",
                json!({"package": single_x64}),
            ),
            process(13, 1, 3, "helper32.exe", json!({"package": single_x86})),
            // Multi-app package (`packageApps: 2`): even when only one app is
            // currently running, Runtime Broker does not merge into it.
            process(
                20,
                1,
                1,
                "writer.exe",
                json!({
                    "appId": "Contoso.Suite_8wekyb3d8bbwe!Writer",
                    "package": multi_pkg,
                    "packageApps": 2,
                    "listedApp": true,
                }),
            ),
            process(21, 1, 2, "RuntimeBroker.exe", json!({"package": multi_pkg})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:pfn:contoso.notes_8wekyb3d8bbwe");
        assert_eq!(keys[1], keys[0]);
        assert_eq!(keys[2], keys[0]);
        assert_eq!(keys[3], keys[0]);
        assert_eq!(keys[4], "g:app:contoso.suite_8wekyb3d8bbwe!writer");
        assert_eq!(keys[5], "g:package:contoso.suite_8wekyb3d8bbwe");
        // Even though backgroundTaskHost started earlier (t=0), the real app
        // leads the group; among brokers/services, non-brokers beat brokers.
        assert!(lead_order(&processes[0]) < lead_order(&processes[2]));
        assert!(lead_order(&processes[3]) < lead_order(&processes[2]));
        assert!(lead_order(&processes[3]) < lead_order(&processes[1]));
    }

    #[test]
    fn a_runtime_broker_goes_with_its_packages_only_app_when_manifest_count_is_unknown() {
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
        // Two apps to choose from: the broker keeps its package family's row.
        assert_eq!(keys[4], "g:package:contoso.client_abc");
        // So does one of a package with no app running, with its siblings.
        assert_eq!(keys[5], "g:package:contoso.idle_abc");
        assert_eq!(keys[6], keys[5]);
    }

    #[test]
    fn msix_notepad_instances_stay_separate_while_pwa_helpers_promote_above_parents() {
        let notepad_pkg = "Microsoft.WindowsNotepad_11.0.0.0_x64__8wekyb3d8bbwe";
        let notepad_app = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
        let processes = [
            process(
                10,
                1,
                1,
                "Notepad.exe",
                json!({
                    "appId": notepad_app,
                    "package": notepad_pkg,
                    "packageApps": 1,
                    "appWindow": true,
                }),
            ),
            process(
                11,
                1,
                2,
                "notepad.exe",
                json!({
                    "appId": notepad_app,
                    "package": notepad_pkg,
                    "packageApps": 1,
                    "appWindow": true,
                }),
            ),
            // A browser spawns a PWA helper, which spawns its own headless child:
            // the PWA detaches from the browser (and any package) while still
            // absorbing its own headless child, and classifies under Apps.
            process(20, 1, 1, "msedge.exe", json!({"appWindow": true})),
            process(
                21,
                20,
                2,
                "pwahelper.exe",
                json!({"appId": "Contoso.Pwa_abc!App", "package": "Contoso.Pwa_1_x64__abc", "packageApps": 1}),
            ),
            process(22, 21, 3, "helper.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], "g:tree:11:2");
        assert_ne!(keys[0], keys[1]);
        assert_eq!(keys[2], "g:tree:20:1");
        assert_eq!(keys[3], "g:tree:21:2");
        assert_eq!(keys[4], keys[3]);
        assert!(processes[3].in_apps());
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
    fn fixed_isolated_hosts_beat_package_and_ancestry_while_critical_only_processes_still_group() {
        let core = json!({"windowsCore": true});
        let app = json!({
            "appId": "Contoso.Term_abc!App",
            "package": "Contoso.Term_1.0.0.0_x64__abc",
            "packageApps": 1,
        });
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
            // Fixed-isolated conhost/WerFault carrying a packaged app identity
            // still stay isolated at Stage 1 (Rank 0 > Stage 4 PackageIdentity).
            process(30, 1, 1, "terminal.exe", app),
            process(
                31,
                30,
                2,
                "conhost.exe",
                json!({
                    "windowsCore": true,
                    "appId": "Contoso.Term_abc!App",
                    "package": "Contoso.Term_1.0.0.0_x64__abc",
                    "packageApps": 1,
                }),
            ),
            process(
                32,
                30,
                3,
                "WerFault.exe",
                json!({
                    "nonAggregatable": true,
                    "appId": "Contoso.Term_abc!App",
                    "package": "Contoso.Term_1.0.0.0_x64__abc",
                    "packageApps": 1,
                }),
            ),
            // A non-listed runtime-critical process (`windowsCore: true`,
            // `nonAggregatable: false`) still absorbs its headless child.
            process(
                40,
                20,
                2,
                "custom-critical.exe",
                json!({"windowsCore": true, "nonAggregatable": false}),
            ),
            process(41, 40, 3, "custom-worker.exe", json!({})),
        ];
        let keys = keys(&processes);
        assert_eq!(keys[0], "g:tree:10:1");
        assert_eq!(keys[1], "g:tree:11:2");
        assert_eq!(keys[2], "g:tree:12:3");
        // Console host stays isolated instead of joining the editor.
        assert_eq!(keys[3], "g:tree:13:4");
        // Service tree merges under its own root below services.exe.
        assert_eq!(keys[4], "g:tree:20:1");
        assert_eq!(keys[5], "g:tree:21:2");
        assert_eq!(keys[6], keys[5]);
        // Packaged conhost and WerFault stay isolated at Stage 1.
        assert_eq!(keys[7], "g:pfn:contoso.term_abc");
        assert_eq!(keys[8], "g:tree:31:2");
        assert_eq!(keys[9], "g:tree:32:3");
        // Runtime-critical non-listed process still aggregates its helper.
        assert_eq!(keys[10], "g:tree:40:2");
        assert_eq!(keys[11], keys[10]);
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
