//! Which processes the treemap shows as one block.
//!
//! The list groups by executable, which is the right unit for ending an
//! application: one row, one action. A treemap asks a different question -
//! what is eating the machine - and by that question a wall of 200
//! svchost blocks answers nothing. So the treemap groups again, one level
//! coarser, and only here: the list keeps its own grouping.
//!
//! Two rules on top of the executable grouping:
//! 1. Windows' own parts become one block each: the system modules PerfScope
//!    names (WSL, virtualisation, graphics, security, search, update, audio,
//!    printing, kernel) and then everything else under the Windows directory.
//! 2. Executables in one directory become one block, so a program's helpers
//!    (an updater, a crash handler, a tunnel) sit with the program.
//!
//! Module names and image lists come from PerfScope's SystemModuleCatalog
//! (MIT, Copyright (c) 2026 Dynesshely), narrowed to what a path alone can
//! decide: no registry reads, no service lookups, no elevation.

use argus_core::ProcessRow;

use crate::model::{self, AppKeys};

/// What a block stands for, which decides its colour and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An application, grouped by directory.
    Application,
    /// A named Windows module, such as the WSL subsystem.
    Module(Module),
    /// Everything else Windows runs: one block.
    Windows,
}

/// The Windows modules the treemap keeps apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Wsl,
    Virtual,
    Graphics,
    Drivers,
    Security,
    Search,
    Update,
    Audio,
    Print,
    Kernel,
}

impl Module {
    /// The module's id, as it appears in a block key.
    pub fn id(self) -> &'static str {
        match self {
            Self::Wsl => "wsl",
            Self::Virtual => "virtual",
            Self::Graphics => "graphics",
            Self::Drivers => "drivers",
            Self::Security => "security",
            Self::Search => "search",
            Self::Update => "update",
            Self::Audio => "audio",
            Self::Print => "print",
            Self::Kernel => "kernel",
        }
    }
}

/// One block of the treemap: its key, what it is called, and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Stable key: sys:windows, module:<id>, dir:<path> or the list's own key.
    pub key: String,
    /// The process the block is named and pictured after.
    pub title: String,
    /// The list row this block stands for: the heaviest member's application
    /// key, so pressing a block selects that row.
    pub row_key: String,
    /// That row's key when it is a lone process: an app of one process is its
    /// own instance row, not an application group.
    pub instance_key: String,
    pub kind: Kind,
    /// How many processes the block holds.
    pub members: usize,
    /// The summed weight (CPU percent, or bytes for memory).
    pub value: f64,
    pub icon: Option<u32>,
}

/// How a tile's weight adds up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// Percent of the whole machine.
    Cpu,
    /// Private working set, bytes.
    Memory,
}

impl Metric {
    fn weight(self, p: &ProcessRow) -> f64 {
        match self {
            Self::Cpu => f64::from(p.cpu),
            Self::Memory => p.private_ws as f64,
        }
    }
}

/// Groups the processes into the blocks the treemap draws, heaviest first.
///
/// Blocks that weigh nothing are left out: an idle application would only
/// take an unreadable sliver. Ties keep the heavier single process first.
pub fn tiles(processes: &[ProcessRow], metric: Metric) -> Vec<Tile> {
    tiles_filtered(processes, metric, |_| true)
}

/// The same, keeping only the processes `keep` accepts: the page's search
/// narrows the blocks the way it narrows the rows.
pub fn tiles_filtered(
    processes: &[ProcessRow],
    metric: Metric,
    keep: impl Fn(&ProcessRow) -> bool,
) -> Vec<Tile> {
    // One pass over the whole list: the row keys are worked out together,
    // since a process's row can depend on the ones around it.
    let keys = AppKeys::of(processes);
    let mut by_key: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for (at, p) in processes.iter().enumerate() {
        if !keep(p) {
            continue;
        }
        let key = tile_key(p, &keys, at);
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
            // The heaviest process names and pictures the block; the list does
            // the same with the earliest one, and either reads as the app itself.
            let lead_at = members.iter().copied().max_by(|&a, &b| {
                metric
                    .weight(&processes[a])
                    .total_cmp(&metric.weight(&processes[b]))
            })?;
            let lead = &processes[lead_at];
            let kind = match key.as_str() {
                "sys:windows" => Kind::Windows,
                k if k.starts_with("module:") => Kind::Module(module_for(&key)),
                _ => Kind::Application,
            };
            Some(Tile {
                key,
                title: title_of(lead),
                row_key: keys.get(lead_at).to_owned(),
                instance_key: model::identity(lead),
                kind,
                members: members.len(),
                value,
                icon: lead.icon,
            })
        })
        .collect();

    tiles.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    tiles
}

/// The block a process belongs to.
pub fn tile_key(p: &ProcessRow, keys: &AppKeys, at: usize) -> String {
    let name = p.name.to_ascii_lowercase();
    let path = p.path.as_deref().unwrap_or("").to_ascii_lowercase();
    let base = exe_base(&name);

    // Modules first: lsass is a system process, but it is more useful in
    // Security than in a block with every service host.
    if let Some(module) = module_of(base, &path) {
        return format!("module:{}", module.id());
    }
    if is_windows_part(base, &path) {
        return "sys:windows".to_string();
    }
    if let Some(dir) = parent_dir(&path) {
        return format!("dir:{dir}");
    }
    keys.get(at).to_owned()
}

/// The image name without its extension.
fn exe_base(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

/// The directory a path is in, without a trailing separator.
fn parent_dir(path: &str) -> Option<&str> {
    if path.is_empty() {
        return None;
    }
    let at = path.rfind(['\\', '/'])?;
    if at == 0 {
        return None;
    }
    Some(&path[..at])
}

fn title_of(p: &ProcessRow) -> String {
    match &p.description {
        Some(description) if !description.is_empty() => description.to_string(),
        _ => exe_base(&p.name).to_string(),
    }
}

/// The module a process belongs to, by image name first and by path after.
fn module_of(base: &str, path: &str) -> Option<Module> {
    if let Some(module) = MODULE_IMAGES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(base))
        .map(|(_, module)| *module)
    {
        return Some(module);
    }
    MODULE_PATHS
        .iter()
        .find(|(fragment, _)| path.contains(fragment))
        .map(|(_, module)| *module)
}

/// Whether a process is part of Windows itself.
fn is_windows_part(base: &str, path: &str) -> bool {
    if WINDOWS_IMAGES
        .iter()
        .any(|name| name.eq_ignore_ascii_case(base))
    {
        return true;
    }
    // Programs users installed under the Windows directory are not Windows:
    // explorer.exe is the shell, and a game may live in C:\\Windows\\Games.
    if USER_SHELL_IMAGES
        .iter()
        .any(|name| name.eq_ignore_ascii_case(base))
    {
        return false;
    }
    path.starts_with("c:\\windows\\")
        || path.starts_with("\\windows\\")
        || path.contains("\\windows\\system32\\")
        || path.contains("\\windows\\syswow64\\")
        || path.contains("\\windows\\winsxs\\")
}

fn module_for(key: &str) -> Module {
    let id = key.strip_prefix("module:").unwrap_or("");
    [
        Module::Wsl,
        Module::Virtual,
        Module::Graphics,
        Module::Drivers,
        Module::Security,
        Module::Search,
        Module::Update,
        Module::Audio,
        Module::Print,
        Module::Kernel,
    ]
    .into_iter()
    .find(|module| module.id() == id)
    // Unreachable for keys this module builds; kept total rather than panic.
    .unwrap_or(Module::Kernel)
}

/// Image names that name a module on their own.
const MODULE_IMAGES: &[(&str, Module)] = &[
    // WSL and its Linux processes.
    ("vmmemwsl", Module::Wsl),
    ("wsl", Module::Wsl),
    ("wslhost", Module::Wsl),
    ("wslservice", Module::Wsl),
    ("wslconfig", Module::Wsl),
    ("wslg", Module::Wsl),
    ("weston", Module::Wsl),
    ("bash", Module::Wsl),
    // Virtual machines and container runtimes.
    ("vmmem", Module::Virtual),
    ("vmwp", Module::Virtual),
    ("vmcompute", Module::Virtual),
    ("vmms", Module::Virtual),
    ("docker", Module::Virtual),
    ("dockerd", Module::Virtual),
    ("com.docker.backend", Module::Virtual),
    ("com.docker.build", Module::Virtual),
    ("com.docker.proxy", Module::Virtual),
    ("containerd", Module::Virtual),
    ("vpnkit", Module::Virtual),
    ("vmware-vmx", Module::Virtual),
    ("vmware-hostd", Module::Virtual),
    ("vboxheadless", Module::Virtual),
    ("vboxsvc", Module::Virtual),
    // The desktop compositor and the graphics vendors' helpers.
    ("dwm", Module::Graphics),
    ("nvcontainer", Module::Graphics),
    ("nvsphelper64", Module::Graphics),
    ("nvshare", Module::Graphics),
    ("nvtray", Module::Graphics),
    ("amdrsserv", Module::Graphics),
    ("radeonsoftware", Module::Graphics),
    ("amdfendrsr", Module::Graphics),
    ("igfxem", Module::Graphics),
    ("igfxhk", Module::Graphics),
    ("igfxtray", Module::Graphics),
    // Security and Defender.
    ("lsass", Module::Security),
    ("lsaiso", Module::Security),
    ("msmpeng", Module::Security),
    ("nissrv", Module::Security),
    ("mpcmdrun", Module::Security),
    ("securityhealthservice", Module::Security),
    ("securityhealthsystray", Module::Security),
    ("smartscreen", Module::Security),
    // Search.
    ("searchindexer", Module::Search),
    ("searchprotocolhost", Module::Search),
    ("searchfilterhost", Module::Search),
    ("searchui", Module::Search),
    // Windows Update and servicing.
    ("tiworker", Module::Update),
    ("trustedinstaller", Module::Update),
    ("musnotification", Module::Update),
    ("usoclient", Module::Update),
    ("waasmedicagent", Module::Update),
    ("mousocoreworker", Module::Update),
    ("usocoreworker", Module::Update),
    ("compattelrunner", Module::Update),
    // Audio and printing back ends.
    ("audiodg", Module::Audio),
    ("spoolsv", Module::Print),
    // The kernel and the session's own processes.
    ("system", Module::Kernel),
    ("registry", Module::Kernel),
    ("memory compression", Module::Kernel),
    ("secure system", Module::Kernel),
    ("smss", Module::Kernel),
    ("csrss", Module::Kernel),
    ("wininit", Module::Kernel),
    ("winlogon", Module::Kernel),
    ("services", Module::Kernel),
    ("fontdrvhost", Module::Kernel),
];

/// Path fragments that name a module when the image name does not.
const MODULE_PATHS: &[(&str, Module)] = &[
    ("\\system32\\lxss\\", Module::Wsl),
    ("\\system32\\wsl", Module::Wsl),
    ("\\docker\\", Module::Virtual),
    ("\\vmware\\", Module::Virtual),
    ("\\virtualbox\\", Module::Virtual),
    ("\\nvidia corporation\\", Module::Graphics),
    ("\\amd\\cnext\\", Module::Graphics),
    ("\\radeon\\", Module::Graphics),
    ("\\driverstore\\", Module::Drivers),
    ("\\program files\\asus\\", Module::Drivers),
    ("\\program files (x86)\\asus\\", Module::Drivers),
    ("\\program files\\amd\\", Module::Drivers),
    ("\\program files\\ati technologies\\", Module::Drivers),
    ("\\program files\\realtek\\", Module::Drivers),
    ("\\program files (x86)\\realtek\\", Module::Drivers),
    ("\\programdata\\asus\\", Module::Drivers),
    ("\\windows defender\\", Module::Security),
];

/// Windows' own images, for when the path is not readable.
const WINDOWS_IMAGES: &[&str] = &[
    "svchost",
    "csrss",
    "lsass",
    "services",
    "wininit",
    "smss",
    "winlogon",
    "fontdrvhost",
    "dwm",
    "sihost",
    "conhost",
    "dllhost",
    "audiodg",
    "wmiprvse",
    "runtimebroker",
    "taskhostw",
    "searchindexer",
    "searchprotocolhost",
    "searchfilterhost",
    "ctfmon",
    "textinputhost",
    "system",
    "registry",
    "idle",
    "memory compression",
    "secure system",
];

/// Images that live in the Windows directory but are the user's, not Windows'.
const USER_SHELL_IMAGES: &[&str] = &["explorer", "notepad", "calc", "mspaint"];

#[cfg(test)]
mod tests;
