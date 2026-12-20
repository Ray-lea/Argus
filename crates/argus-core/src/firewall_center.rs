//! Read-only inventory of host firewalls: the built-in Windows Defender
//! Firewall and well-known open-source third-party products (simplewall,
//! TinyWall, Portmaster).
//!
//! Every reported state is an OS fact: an uninstall registry entry, an SCM
//! service state, a running process image or an executable file found in a
//! conventional install directory. Name similarity, traffic correlation or
//! counter pairing never produce an "installed" or "running" result. This
//! module only reads: it never changes firewall policy, stops a service or
//! spawns a detected program. The privileged rule-write channel is designed
//! but not implemented here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::apps::{list_installed_apps, split_command_line};
use crate::services::{ServiceCatalog, ServiceInfo};

/// One firewall product known to Argus. The list always includes the
/// built-in Defender entry, even when it reports not installed on a
/// non-Windows host, so the UI can render a stable catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FirewallProduct {
    /// Stable machine id: `defender`, `simplewall`, `tinywall` or
    /// `portmaster`.
    pub id: String,
    /// Vendor product proper name. Not translated; the UI maps `id` to a
    /// localized label and uses this as a fallback.
    pub display_name: String,
    /// An uninstall entry, a registered service, a located executable or a
    /// running matching process image exists.
    pub installed: bool,
    /// Display version from the uninstall entry when available.
    pub version: Option<String>,
    /// Absolute path of the GUI/front-end executable when located.
    pub exe_path: Option<String>,
    /// True when a matching service or process image is currently running.
    pub running: bool,
    /// True when a matching SCM service is in the `running` state.
    pub service_running: bool,
    /// Official project/site URL, opened only by an explicit user click.
    /// Empty for the built-in entry, whose front end is a system URI.
    pub website: String,
    /// Built-in OS component: its front end is a system protocol rather than
    /// a bundled executable.
    pub builtin: bool,
}

/// Static detection catalog for one third-party product. All token lists are
/// matched case-insensitively; service keys are exact SCM key names while
/// display tokens are substrings of the localized display name.
struct ProductSpec {
    id: &'static str,
    display_name: &'static str,
    website: &'static str,
    registry_name_tokens: &'static [&'static str],
    registry_publisher_tokens: &'static [&'static str],
    service_names: &'static [&'static str],
    service_display_tokens: &'static [&'static str],
    process_images: &'static [&'static str],
    /// Directory names appended to each program-files root.
    install_dirs: &'static [&'static str],
    /// Executable file names probed inside the install directory and its
    /// conventional `bin` subdirectory.
    exe_names: &'static [&'static str],
}

const SIMPLEWALL: ProductSpec = ProductSpec {
    id: "simplewall",
    display_name: "simplewall",
    website: "https://github.com/henrypp/simplewall",
    registry_name_tokens: &["simplewall"],
    registry_publisher_tokens: &["henry++", "henrypp"],
    // simplewall configures WFP directly and ships no fixed-named service;
    // its running state is observed through the process image instead.
    service_names: &[],
    service_display_tokens: &[],
    process_images: &["simplewall.exe"],
    install_dirs: &["simplewall"],
    exe_names: &["simplewall.exe"],
};

const TINYWALL: ProductSpec = ProductSpec {
    id: "tinywall",
    display_name: "TinyWall",
    website: "https://tinywall.pados.hu/",
    registry_name_tokens: &["tinywall"],
    registry_publisher_tokens: &["pylorak", "tinywall"],
    service_names: &["tinywallservice"],
    service_display_tokens: &["tinywall"],
    process_images: &["tinywall.exe", "tinywallservice.exe"],
    install_dirs: &["TinyWall"],
    exe_names: &["TinyWall.exe"],
};

const PORTMASTER: ProductSpec = ProductSpec {
    id: "portmaster",
    display_name: "Portmaster",
    website: "https://github.com/safing/portmaster",
    registry_name_tokens: &["portmaster"],
    registry_publisher_tokens: &["safing"],
    service_names: &["portmastercore"],
    service_display_tokens: &["portmaster core"],
    process_images: &[
        "portmaster-start.exe",
        "portmaster-core.exe",
        "portmaster-app.exe",
        "portmaster-notifier.exe",
    ],
    install_dirs: &["Portmaster"],
    exe_names: &["portmaster-start.exe", "portmaster-app.exe"],
};

/// The fixed third-party catalog in display order.
const THIRD_PARTY: &[ProductSpec] = &[SIMPLEWALL, TINYWALL, PORTMASTER];

/// Reads the uninstall hives, SCM services and running process images, then
/// assembles the product catalog. Never spawns anything and never fails:
/// unavailable enumeration degrades to empty inputs.
pub fn detect_firewalls() -> Vec<FirewallProduct> {
    let apps = list_installed_apps();
    let services = ServiceCatalog::default().list().unwrap_or_default();
    let running_names = running_process_names();
    detect_firewalls_from(
        &apps,
        &services,
        &running_names,
        &program_roots(),
        system_root().as_deref(),
        Path::is_file,
    )
}

/// Pure assembly policy separated from the OS probes so matching, precedence
/// and status merging can be unit tested with faked inputs.
pub fn detect_firewalls_from(
    apps: &[crate::apps::InstalledApp],
    services: &[ServiceInfo],
    running_names: &HashSet<String>,
    program_roots: &[PathBuf],
    system_root: Option<&Path>,
    is_file: impl Fn(&Path) -> bool,
) -> Vec<FirewallProduct> {
    let mut products = Vec::with_capacity(THIRD_PARTY.len() + 1);
    products.push(defender_product(services, system_root, &is_file));
    for spec in THIRD_PARTY {
        products.push(assemble_product(
            spec,
            apps,
            services,
            running_names,
            program_roots,
            &is_file,
        ));
    }
    products
}

fn defender_product(
    services: &[ServiceInfo],
    system_root: Option<&Path>,
    is_file: &impl Fn(&Path) -> bool,
) -> FirewallProduct {
    // MpsSvc is the Windows Defender Firewall service. BFE hosts the WFP
    // engine but also serves other consumers, so it is only used as an
    // install-presence signal, never as the firewall running state.
    let mps = services
        .iter()
        .find(|service| service.name.eq_ignore_ascii_case("MpsSvc"));
    let service_running = mps.is_some_and(|service| service.state == "running");
    let api_present =
        system_root.is_some_and(|root| is_file(&root.join("System32").join("FirewallAPI.dll")));
    FirewallProduct {
        id: "defender".to_owned(),
        display_name: "Windows Defender Firewall".to_owned(),
        installed: mps.is_some() || api_present,
        version: None,
        exe_path: None,
        running: service_running,
        service_running,
        website: String::new(),
        builtin: true,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RegistryHit {
    version: Option<String>,
    install_dir: Option<PathBuf>,
}

fn text_contains_any(haystack: &str, tokens: &[&str]) -> bool {
    if tokens.is_empty() {
        return false;
    }
    let haystack = haystack.to_ascii_lowercase();
    tokens.iter().any(|token| haystack.contains(token))
}

fn registry_hit(spec: &ProductSpec, apps: &[crate::apps::InstalledApp]) -> Option<RegistryHit> {
    let app = apps.iter().find(|app| {
        text_contains_any(&app.name, spec.registry_name_tokens)
            || text_contains_any(&app.publisher, spec.registry_publisher_tokens)
    })?;
    let install_dir = dir_from_uninstall_command(&app.uninstall_string)
        .or_else(|| dir_from_uninstall_command(&app.quiet_uninstall_string));
    let version = Some(app.version.trim().to_owned()).filter(|value| !value.is_empty());
    Some(RegistryHit {
        version,
        install_dir,
    })
}

/// The uninstaller of a per-machine package often lives in the install root,
/// so its absolute executable path identifies that root. `MsiExec.exe /X{}`
/// and other bare commands carry no directory and yield None.
fn dir_from_uninstall_command(command: &str) -> Option<PathBuf> {
    let (program, _) = split_command_line(command);
    if program.is_empty() {
        return None;
    }
    let path = Path::new(&program);
    if !path.is_absolute() {
        return None;
    }
    path.parent().map(Path::to_path_buf)
}

fn service_match(spec: &ProductSpec, services: &[ServiceInfo]) -> (bool, bool) {
    let mut exists = false;
    let mut running = false;
    for service in services {
        let key = service.name.to_ascii_lowercase();
        let display = service.display_name.to_ascii_lowercase();
        let exact_key = spec.service_names.contains(&key.as_str());
        let display_hit = text_contains_any(&display, spec.service_display_tokens);
        if exact_key || display_hit {
            exists = true;
            if service.state == "running" {
                running = true;
            }
        }
    }
    (exists, running)
}

fn process_running(spec: &ProductSpec, running_names: &HashSet<String>) -> bool {
    spec.process_images
        .iter()
        .any(|image| running_names.contains(*image))
}

/// Probes the registry-derived directory first, then each conventional
/// program-files root with the product's directory name. Only the directory
/// itself and its standard `bin` subdirectory are checked: no recursive scan.
fn locate_exe(
    spec: &ProductSpec,
    registry_dir: Option<&Path>,
    program_roots: &[PathBuf],
    is_file: &impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = registry_dir {
        dirs.push(dir.to_path_buf());
    }
    for root in program_roots {
        for name in spec.install_dirs {
            dirs.push(root.join(name));
        }
    }
    for dir in dirs {
        for exe in spec.exe_names {
            let candidate = dir.join(exe);
            if is_file(&candidate) {
                return Some(candidate);
            }
            let bin_candidate = dir.join("bin").join(exe);
            if is_file(&bin_candidate) {
                return Some(bin_candidate);
            }
        }
    }
    None
}

fn assemble_product(
    spec: &ProductSpec,
    apps: &[crate::apps::InstalledApp],
    services: &[ServiceInfo],
    running_names: &HashSet<String>,
    program_roots: &[PathBuf],
    is_file: &impl Fn(&Path) -> bool,
) -> FirewallProduct {
    let registry = registry_hit(spec, apps);
    let (service_exists, service_running) = service_match(spec, services);
    let process_running = process_running(spec, running_names);
    let registry_dir = registry.as_ref().and_then(|hit| hit.install_dir.as_deref());
    let exe_path = locate_exe(spec, registry_dir, program_roots, is_file);
    let installed = registry.is_some() || service_exists || exe_path.is_some() || process_running;
    FirewallProduct {
        id: spec.id.to_owned(),
        display_name: spec.display_name.to_owned(),
        installed,
        version: registry.as_ref().and_then(|hit| hit.version.clone()),
        exe_path: exe_path.map(|path| path.to_string_lossy().into_owned()),
        running: service_running || process_running,
        service_running,
        website: spec.website.to_owned(),
        builtin: false,
    }
}

fn program_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(key) {
            roots.push(PathBuf::from(base));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs"));
    }
    roots
}

fn system_root() -> Option<PathBuf> {
    std::env::var_os("SystemRoot").map(PathBuf::from)
}

/// Lower-cased file names of every currently running process image. Used
/// only as a liveness fact for products whose service is not fixed-named.
#[cfg(windows)]
pub fn running_process_names() -> HashSet<String> {
    use windows::Win32::System::ProcessStatus::K32EnumProcesses;

    let mut pids: Vec<u32> = vec![0; 2048];
    let mut needed: u32 = 0;
    let capacity_bytes = (pids.len() * std::mem::size_of::<u32>()) as u32;
    // A single resize retry covers unusually large process counts.
    let enumeration = unsafe { K32EnumProcesses(pids.as_mut_ptr(), capacity_bytes, &mut needed) };
    if enumeration.as_bool() && needed as usize == capacity_bytes as usize {
        pids.resize(8192, 0);
        let capacity_bytes = (pids.len() * std::mem::size_of::<u32>()) as u32;
        let _ = unsafe { K32EnumProcesses(pids.as_mut_ptr(), capacity_bytes, &mut needed) };
    }
    let count = (needed as usize / std::mem::size_of::<u32>()).min(pids.len());
    let mut names = HashSet::with_capacity(count);
    for pid in pids.into_iter().take(count) {
        if pid == 0 {
            continue;
        }
        // OpenProcess + QueryFullProcessImageNameW; protected processes fail
        // and are simply absent, which only weakens this optional signal.
        if let Some(image) = crate::details::image_path_of(pid)
            && let Some(file_name) = Path::new(&image).file_name()
        {
            names.insert(file_name.to_string_lossy().to_ascii_lowercase());
        }
    }
    names
}

/// Process enumeration is a Windows-only probe; non-Windows hosts still get
/// the catalog assembly for portable tests with an empty liveness set.
#[cfg(not(windows))]
pub fn running_process_names() -> HashSet<String> {
    HashSet::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::InstalledApp;

    fn app(name: &str, version: &str, publisher: &str, uninstall: &str) -> InstalledApp {
        InstalledApp {
            name: name.to_owned(),
            version: version.to_owned(),
            publisher: publisher.to_owned(),
            uninstall_string: uninstall.to_owned(),
            ..Default::default()
        }
    }

    fn service(name: &str, display: &str, state: &'static str) -> ServiceInfo {
        ServiceInfo {
            name: name.to_owned(),
            display_name: display.to_owned(),
            state,
            ..Default::default()
        }
    }

    fn assemble(
        apps: &[InstalledApp],
        services: &[ServiceInfo],
        names: &[&str],
        roots: &[PathBuf],
        system_root: Option<&Path>,
        is_file: impl Fn(&Path) -> bool,
    ) -> Vec<FirewallProduct> {
        let name_set: HashSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
        detect_firewalls_from(apps, services, &name_set, roots, system_root, is_file)
    }

    fn by_id<'a>(products: &'a [FirewallProduct], id: &str) -> &'a FirewallProduct {
        products
            .iter()
            .find(|product| product.id == id)
            .expect("product entry")
    }

    #[test]
    fn defender_reports_running_from_mpssvc_without_files() {
        let services = [service("MpsSvc", "Windows Defender Firewall", "running")];
        let products = assemble(&[], &services, &[], &[], None, |_| false);
        let defender = by_id(&products, "defender");
        assert!(defender.builtin);
        assert!(defender.installed);
        assert!(defender.service_running);
        assert!(defender.running);
        assert!(defender.exe_path.is_none());
        assert!(defender.website.is_empty());
    }

    #[test]
    fn defender_installed_via_api_file_but_stopped_service() {
        let system_root = PathBuf::from(r"C:\Windows");
        let products = assemble(&[], &[], &[], &[], Some(&system_root), |path| {
            path == Path::new(r"C:\Windows\System32\FirewallAPI.dll")
        });
        let defender = by_id(&products, "defender");
        assert!(defender.installed);
        assert!(!defender.service_running);
        assert!(!defender.running);
    }

    #[test]
    fn defender_absent_without_service_or_api_file() {
        let products = assemble(&[], &[], &[], &[], None, |_| false);
        let defender = by_id(&products, "defender");
        assert!(!defender.installed);
        assert!(!defender.running);
    }

    #[test]
    fn simplewall_registry_hit_yields_version_and_exe() {
        let root = PathBuf::from(r"C:\Program Files\simplewall");
        let exe = root.join("simplewall.exe");
        let apps = [app(
            "simplewall",
            "3.8.5",
            "Henry++",
            r#""C:\Program Files\simplewall\uninstall.exe" /S"#,
        )];
        let products = assemble(&apps, &[], &[], &[], None, |path| path == exe);
        let simplewall = by_id(&products, "simplewall");
        assert!(simplewall.installed);
        assert_eq!(simplewall.version.as_deref(), Some("3.8.5"));
        assert_eq!(
            simplewall.exe_path.as_deref(),
            Some(r"C:\Program Files\simplewall\simplewall.exe")
        );
        assert!(!simplewall.running);
        assert_eq!(simplewall.website, "https://github.com/henrypp/simplewall");
    }

    #[test]
    fn tinywall_running_service_implies_installed_without_registry_or_files() {
        let services = [service("TinyWallService", "TinyWall Service", "running")];
        let products = assemble(&[], &services, &[], &[], None, |_| false);
        let tinywall = by_id(&products, "tinywall");
        assert!(tinywall.installed);
        assert!(tinywall.service_running);
        assert!(tinywall.running);
        assert!(tinywall.exe_path.is_none());
    }

    #[test]
    fn stopped_service_is_installed_but_not_running() {
        let services = [service(
            "PortmasterCore",
            "Portmaster Core Service",
            "stopped",
        )];
        let products = assemble(&[], &services, &[], &[], None, |_| false);
        let portmaster = by_id(&products, "portmaster");
        assert!(portmaster.installed);
        assert!(!portmaster.service_running);
        assert!(!portmaster.running);
    }

    #[test]
    fn portmaster_process_image_implies_running_and_installed() {
        let products = assemble(
            &[],
            &[],
            &["portmaster-core.exe", "other.exe"],
            &[],
            None,
            |_| false,
        );
        let portmaster = by_id(&products, "portmaster");
        assert!(portmaster.installed);
        assert!(portmaster.running);
        assert!(!portmaster.service_running);
    }

    #[test]
    fn common_root_layout_locates_exe_without_registry_entry() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let expected = Path::new(r"C:\Program Files\TinyWall\TinyWall.exe").to_path_buf();
        let products = assemble(&[], &[], &[], &roots, None, |path| path == expected);
        let tinywall = by_id(&products, "tinywall");
        assert!(tinywall.installed);
        assert_eq!(
            tinywall.exe_path.as_deref(),
            Some(r"C:\Program Files\TinyWall\TinyWall.exe")
        );
    }

    #[test]
    fn portmaster_bin_subdirectory_is_probed() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let expected =
            Path::new(r"C:\Program Files\Portmaster\bin\portmaster-start.exe").to_path_buf();
        let products = assemble(&[], &[], &[], &roots, None, |path| path == expected);
        let portmaster = by_id(&products, "portmaster");
        assert_eq!(
            portmaster.exe_path.as_deref(),
            Some(r"C:\Program Files\Portmaster\bin\portmaster-start.exe")
        );
    }

    #[test]
    fn unrelated_firewall_names_do_not_match() {
        let apps = [
            app(
                "Contoso Firewall Manager",
                "1.0",
                "Contoso Ltd",
                r"C:\Contoso\unins.exe",
            ),
            app(
                "Windows Defender",
                "",
                "Microsoft Corporation",
                "MsiExec.exe /X{DEF}",
            ),
        ];
        let products = assemble(&apps, &[], &[], &[], None, |_| false);
        for id in ["simplewall", "tinywall", "portmaster"] {
            let product = by_id(&products, id);
            assert!(!product.installed, "{id} must not match unrelated entries");
            assert!(product.exe_path.is_none());
        }
    }

    #[test]
    fn empty_host_reports_full_catalog_all_uninstalled() {
        let products = assemble(&[], &[], &[], &[], None, |_| false);
        assert_eq!(products.len(), 4);
        for id in ["defender", "simplewall", "tinywall", "portmaster"] {
            let product = by_id(&products, id);
            if id == "defender" {
                assert!(!product.installed);
            } else {
                assert!(!product.installed);
                assert!(!product.running);
                assert!(!product.website.is_empty());
            }
        }
    }

    #[test]
    fn uninstall_command_directory_extraction_rules() {
        assert_eq!(
            dir_from_uninstall_command(r#""D:\Apps\TinyWall\uninstall.exe" /S"#).unwrap(),
            PathBuf::from(r"D:\Apps\TinyWall")
        );
        assert!(dir_from_uninstall_command("MsiExec.exe /X{1234}").is_none());
        assert!(dir_from_uninstall_command("").is_none());
    }
}
