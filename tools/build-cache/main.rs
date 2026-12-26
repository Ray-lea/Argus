//! One-shot native worker for scripts/build-cache.mjs. Cargo itself holds
//! OS file locks; Node's exclusive file creation cannot test those locks.
mod scan;
#[cfg(test)]
mod tests;

use scan::{Reason, directory, plain};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && plain(&m))
}

fn profile(root: &Path, name: &str) -> Option<PathBuf> {
    let target = root.join("target");
    if !directory(&target) {
        return None;
    }
    let (base, name) = match name {
        "debug" | "quick" | "release" => (target, name),
        "check" => (target.join("rust-analyzer"), "debug"),
        _ => return None,
    };
    let path = base.join(name);
    if !directory(&base) || !directory(&path) || !regular(&base.join("CACHEDIR.TAG")) {
        return None;
    }
    fs::read(base.join("CACHEDIR.TAG"))
        .ok()?
        .starts_with(b"Signature: 8a477f597d28d172789f06886806bc55")
        .then_some(path)
}

fn try_locks(profile: &Path) -> Option<Vec<File>> {
    let mut locks = Vec::new();
    for name in [".cargo-build-lock", ".cargo-artifact-lock", ".cargo-lock"] {
        let path = profile.join(name);
        if !regular(&path) {
            return None;
        }
        let file = File::options().read(true).write(true).open(path).ok()?;
        file.try_lock().ok()?;
        locks.push(file);
    }
    Some(locks)
}

// Scan without blocking builds. Hold the locks for one unit at a time.
// Never move a directory out from under an editor or another reader.
fn reclaim(root: &Path, name: &str, entry: &scan::Entry) -> io::Result<bool> {
    let Some(profile) = profile(root, name) else {
        return Ok(false);
    };
    let Some(_locks) = try_locks(&profile) else {
        return Ok(false);
    };
    let Ok(relative) = entry.path.strip_prefix(&profile) else {
        return Ok(false);
    };
    let mut dir = profile;
    for component in relative.components() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Ok(false);
        }
        dir.push(component);
        if !directory(&dir) {
            return Ok(false);
        }
    }
    if !scan::snapshot(&dir).is_ok_and(|s| s == entry.state) {
        return Ok(false);
    }
    fs::remove_dir_all(dir)?;
    Ok(true)
}

fn run(root: &Path, name: &str, budget: u64, apply: bool, now: SystemTime) -> io::Result<()> {
    let Some(dir) = profile(root, name) else {
        println!("unavailable");
        return Ok(());
    };
    if try_locks(&dir).is_none() {
        println!("busy");
        return Ok(());
    }
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    let locked = scan::Lock::parse(&lock);
    if locked.versions.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let entries = scan::inventory(&dir, &locked);
    let total = entries.iter().map(|e| e.state.bytes).sum::<u64>();
    let candidates = scan::plan(&entries, budget, now);
    // Counted for the report, whatever the mode: never among the candidates.
    let superseded = scan::superseded(&entries, &candidates, budget, now);
    let mut by_reason = [0u64; 3];
    let mut removed = 0u64;
    for (e, reason) in &candidates {
        let index = match reason {
            Reason::Dependency => 0,
            Reason::Compiler => 1,
            Reason::Incremental => 2,
        };
        by_reason[index] += e.state.bytes;
    }
    let mut count = 0;
    if apply && !candidates.is_empty() && lock == fs::read_to_string(root.join("Cargo.lock"))? {
        for (e, _) in &candidates {
            match reclaim(root, name, e) {
                Ok(true) => {
                    removed += e.state.bytes;
                    count += 1;
                }
                Ok(false) => break,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied
                            | io::ErrorKind::DirectoryNotEmpty
                            | io::ErrorKind::NotFound
                    ) =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
    }
    println!(
        "{total} {} {} {} {} {count} {removed} {} {}",
        candidates.len(),
        by_reason[0],
        by_reason[1],
        by_reason[2],
        superseded.len(),
        superseded.iter().map(|e| e.state.bytes).sum::<u64>()
    );
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [profile, budget, mode] = args.as_slice() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let apply = match mode.as_str() {
        "preview" => false,
        "apply" => true,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let budget = budget.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
    run(
        &std::env::current_dir()?,
        profile,
        budget,
        apply,
        SystemTime::now(),
    )
}
