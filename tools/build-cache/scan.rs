//! Inspect only Cargo 1.100 build units and rustc incremental directories.
//! Unknown layouts and directory links are never reclamation candidates.
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const DAY: Duration = Duration::from_secs(86400);

pub fn plain(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false; // FILE_ATTRIBUTE_REPARSE_POINT, including junctions.
        }
    }
    !meta.is_symlink()
}

pub fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && plain(&m))
}

fn prefix(path: &Path, limit: u64) -> Option<String> {
    let m = fs::symlink_metadata(path).ok()?;
    if !plain(&m) || !m.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// What Cargo.lock says about the packages in use.
#[derive(Default)]
pub struct Lock {
    /// `name-version` of every package.
    pub versions: HashSet<String>,
    /// The names of the packages in this repository, vendored ones included.
    own: HashSet<String>,
}

impl Lock {
    /// Cargo writes a name and a version on separate lines per locked
    /// package, and a source for those that come from elsewhere.
    pub fn parse(lock: &str) -> Self {
        let mut parsed = Self::default();
        for entry in lock.split("[[package]]").skip(1) {
            let field = |key: &str| {
                entry
                    .lines()
                    .find_map(|line| line.strip_prefix(key)?.strip_suffix('"'))
            };
            let (Some(name), Some(version)) = (field("name = \""), field("version = \"")) else {
                continue;
            };
            parsed.versions.insert(format!("{name}-{version}"));
            if field("source = \"").is_none() {
                parsed.own.insert(name.to_owned());
            }
        }
        parsed
    }
}

// Read the registry source path in rustc's dep-info, never the version of
// some other dependency mentioned further along the line.
fn registry_id(unit: &Path, package: &str) -> Option<String> {
    let out = unit.join("out");
    if !directory(&out) {
        return None;
    }
    let dep = fs::read_dir(out)
        .ok()?
        .flatten()
        .find(|e| e.path().extension().is_some_and(|s| s == "d"))?;
    let text = prefix(&dep.path(), 4096)?.replace('\\', "/");
    let first = text.split_once(": ")?.1.split_whitespace().next()?;
    let id = first.split_once("/registry/src/")?.1.split('/').nth(1)?;
    id.strip_prefix(package)?
        .strip_prefix('-')?
        .as_bytes()
        .first()?
        .is_ascii_digit()
        .then(|| id.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub bytes: u64,
    newest: SystemTime,
    files: usize,
    programs: bool,
    libraries: bool,
}

// Include nested modification times. A compiler can overwrite an existing
// output without changing the time of the package or hash directory.
pub fn snapshot(path: &Path) -> io::Result<Snapshot> {
    let m = fs::symlink_metadata(path)?;
    if !plain(&m) || !m.is_dir() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut s = Snapshot {
        bytes: 0,
        newest: m.modified()?,
        files: 0,
        programs: false,
        libraries: false,
    };
    for e in fs::read_dir(path)? {
        let e = e?;
        let meta = e.metadata()?;
        if !plain(&meta) || e.file_name() == ".git" || e.file_name() == "Cargo.toml" {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if meta.is_dir() {
            let child = snapshot(&e.path())?;
            s.bytes += child.bytes;
            s.newest = s.newest.max(child.newest);
            s.files += child.files;
            s.programs |= child.programs;
            s.libraries |= child.libraries;
        } else {
            // Editors load proc macros long after Cargo releases its locks.
            // Protect the entire unit, including its fingerprint and dep-info.
            let path = e.path();
            let is = |kinds: &[&str]| {
                path.extension()
                    .is_some_and(|ext| kinds.iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
            };
            s.programs |= is(&["exe"]);
            s.libraries |= is(&["dll", "so", "dylib"]);
            s.bytes += meta.len();
            s.newest = s.newest.max(meta.modified()?);
            s.files += 1;
        }
    }
    Ok(s)
}

#[derive(Debug)]
struct Unit {
    compiler: u64,
    outdated: bool,
    /// For a package of this repository, what the unit builds: its target,
    /// features and profile. Units that agree on it are the same thing built
    /// from other versions of the source tree or its dependencies.
    own: Option<String>,
    /// The hash its dependents record, and those of its own dependencies.
    hash: Option<u64>,
    deps: Vec<u64>,
}

#[derive(Debug)]
enum Kind {
    Unit(Unit),
    Incremental(String),
}

#[derive(Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub state: Snapshot,
    kind: Kind,
}

/// The text of `json` between two markers Cargo writes in this order.
fn between<'a>(json: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(json.split_once(start)?.1.split_once(end)?.0)
}

fn unit_kind(dir: &Path, package: &str, lock: &Lock) -> Option<Kind> {
    let fp = dir.join("fingerprint");
    if !directory(&fp) || !fp.join("invoked.timestamp").is_file() {
        return None;
    }
    let json = fs::read_dir(&fp)
        .ok()?
        .flatten()
        .find(|e| e.path().extension().is_some_and(|s| s == "json"))?;
    let text = prefix(&json.path(), 1 << 20)?;
    // Use the exact u64 written by Cargo. Ignore unrecognized fingerprints.
    let compiler = text
        .strip_prefix("{\"rustc\":")?
        .split_once(',')?
        .0
        .parse()
        .ok()?;
    let registry = registry_id(dir, package);
    let outdated = !lock.versions.is_empty()
        && registry
            .as_ref()
            .is_some_and(|id| !lock.versions.contains(id));
    let name = json.path().file_stem()?.to_str()?.to_owned();
    // Build scripts are small, and what runs them is not in the inventory.
    let own =
        (registry.is_none() && lock.own.contains(package) && !name.starts_with("build-script-"))
            .then(|| {
                let features = between(&text, "\"features\":", ",\"declared_features\":")?;
                let profile = between(&text, "\"profile\":", ",")?;
                Some(format!("{package} {name} {features} {profile}"))
            })
            .flatten();
    // The file holds the bytes of the hash in memory order.
    let hash = prefix(&fp.join(name), 16)
        .and_then(|hash| u64::from_str_radix(&hash, 16).ok())
        .map(u64::swap_bytes);
    let deps = between(&text, "\"deps\":[", "],\"local\"")
        .unwrap_or_default()
        .split(']')
        .filter_map(|dep| dep.rsplit(',').next()?.parse().ok())
        .collect();
    Some(Kind::Unit(Unit {
        compiler,
        outdated,
        own,
        hash,
        deps,
    }))
}

fn incremental_kind(dir: &Path, name: &str) -> Option<Kind> {
    let (krate, hash) = name.rsplit_once('-')?;
    if hash.len() != 13 || !hash.bytes().all(|c| c.is_ascii_alphanumeric()) || krate.is_empty() {
        return None;
    }
    let mut session = false;
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.starts_with("s-") || name.ends_with("-working") {
            return None;
        }
        if entry.file_type().ok()?.is_dir() {
            session |= entry.path().join("dep-graph.bin").is_file();
        } else if !name.ends_with(".lock") {
            return None;
        }
    }
    session.then(|| Kind::Incremental(krate.to_owned()))
}

/// The recognized units and incremental caches, the last written first.
pub fn inventory(profile: &Path, lock: &Lock) -> Vec<Entry> {
    let mut entries = Vec::new();
    fn folders(p: PathBuf) -> Vec<fs::DirEntry> {
        if !directory(&p) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(p) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && plain(&m)))
            .collect()
    }
    for pkg in folders(profile.join("build")) {
        let name = pkg.file_name();
        let Some(name) = name.to_str() else { continue };
        for unit in folders(pkg.path()) {
            let id = unit.file_name();
            let Some(id) = id.to_str() else { continue };
            if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let path = unit.path();
            if let Some(kind) = unit_kind(&path, name, lock)
                && let Ok(state) = snapshot(&path)
            {
                entries.push(Entry { path, state, kind });
            }
        }
    }
    for dir in folders(profile.join("incremental")) {
        let path = dir.path();
        if let Some(kind) = incremental_kind(&path, &dir.file_name().to_string_lossy())
            && let Ok(state) = snapshot(&path)
        {
            entries.push(Entry { path, state, kind });
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.state.newest));
    entries
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Dependency,
    Compiler,
    Incremental,
}

/// Age is based on the last write, not a last-access timestamp. Preserve
/// recent variants even if this leaves the profile above its soft limit.
/// Takes the entries in the order of `inventory`.
pub fn plan(entries: &[Entry], budget: u64, now: SystemTime) -> Vec<(&Entry, Reason)> {
    let mut compilers = HashMap::new();
    let mut newest = None;
    for e in entries.iter() {
        if let Kind::Unit(unit) = &e.kind {
            newest.get_or_insert(unit.compiler);
            compilers.entry(unit.compiler).or_insert(e.state.newest);
        }
    }
    let mut kept = HashMap::new();
    let mut expired = Vec::new();
    let mut pressure = Vec::new();
    let mut bytes = entries.iter().map(|e| e.state.bytes).sum::<u64>();
    for e in entries.iter() {
        let age = now.duration_since(e.state.newest).unwrap_or_default();
        if e.state.programs || e.state.libraries {
            continue;
        }
        let reason = match &e.kind {
            Kind::Unit(unit) if unit.outdated => Reason::Dependency,
            Kind::Unit(Unit { compiler, .. })
                if Some(*compiler) != newest
                    && now.duration_since(compilers[compiler]).unwrap_or_default() >= DAY * 7 =>
            {
                Reason::Compiler
            }
            Kind::Incremental(name) => {
                let n = kept.entry(name).or_insert(0);
                *n += 1;
                if *n <= 3 || name == "build_script_build" {
                    continue;
                }
                Reason::Incremental
            }
            _ => continue,
        };
        if age >= DAY * 14 {
            expired.push((e, reason));
            bytes -= e.state.bytes;
        } else if age >= DAY {
            pressure.push((e, reason));
        }
    }
    for (e, reason) in pressure.into_iter().rev() {
        if bytes <= budget {
            break;
        }
        bytes -= e.state.bytes;
        expired.push((e, reason));
    }
    expired
}

/// Builds of this repository's own packages that later ones replaced: all but
/// the last three of the same thing, unless something that stays still depends
/// on them. Chosen by the ages and the budget of `plan`, with `planned` gone.
///
/// Reported only. Nothing removes these: they include test programs, and one
/// that is running would leave a unit half deleted.
pub fn superseded<'a>(
    entries: &'a [Entry],
    planned: &[(&Entry, Reason)],
    budget: u64,
    now: SystemTime,
) -> Vec<&'a Entry> {
    let planned: HashSet<&Path> = planned.iter().map(|(e, _)| e.path.as_path()).collect();
    let mut kept = HashMap::new();
    let mut old = HashMap::new();
    let mut stays = Vec::new();
    let mut units: HashMap<u64, Vec<&Entry>> = HashMap::new();
    for e in entries.iter().filter(|e| !planned.contains(&*e.path)) {
        let Kind::Unit(unit) = &e.kind else { continue };
        if let Some(hash) = unit.hash {
            units.entry(hash).or_default().push(e);
        }
        if let Some(own) = &unit.own
            && !e.state.libraries
        {
            let n = kept.entry(own).or_insert(0);
            *n += 1;
            if *n > 3 && now.duration_since(e.state.newest).unwrap_or_default() >= DAY {
                old.insert(e.path.as_path(), e);
                continue;
            }
        }
        stays.push(unit);
    }
    // What stays keeps its dependencies, and they keep theirs.
    while let Some(unit) = stays.pop() {
        for dep in unit
            .deps
            .iter()
            .filter_map(|hash| units.get(hash))
            .flatten()
        {
            if old.remove(&*dep.path).is_some()
                && let Kind::Unit(unit) = &dep.kind
            {
                stays.push(unit);
            }
        }
    }
    let mut bytes = entries
        .iter()
        .filter(|e| !planned.contains(&*e.path))
        .map(|e| e.state.bytes)
        .sum::<u64>();
    // Oldest first: those past the age limit come before what only the budget asks for.
    let mut chosen = Vec::new();
    for e in entries.iter().rev().filter(|e| old.contains_key(&*e.path)) {
        let age = now.duration_since(e.state.newest).unwrap_or_default();
        if age < DAY * 14 && bytes <= budget {
            break;
        }
        bytes -= e.state.bytes;
        chosen.push(e);
    }
    chosen
}
