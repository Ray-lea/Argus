use super::*;
use scan::DAY;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("argus-cache-test-{}-{id}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("Cargo.lock"),
            "[[package]]\nname = \"sample\"\nversion = \"2.0.0\"\n",
        )
        .unwrap();
        let p = root.join("target/debug");
        fs::create_dir_all(&p).unwrap();
        fs::write(
            root.join("target/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        for name in [".cargo-build-lock", ".cargo-artifact-lock", ".cargo-lock"] {
            File::create(p.join(name)).unwrap();
        }
        Self(root)
    }

    fn debug(&self) -> PathBuf {
        self.0.join("target/debug")
    }
    fn unit(&self, hash: u64, compiler: u64, version: &str) -> PathBuf {
        let dir = self.debug().join(format!("build/sample/{hash:016x}"));
        fs::create_dir_all(dir.join("fingerprint")).unwrap();
        fs::create_dir_all(dir.join("out")).unwrap();
        fs::write(
            dir.join("out/sample.d"),
            format!("lib: C:\\registry\\src\\index\\sample-{version}\\src\\lib.rs"),
        )
        .unwrap();
        fs::write(
            dir.join("fingerprint/lib-sample.json"),
            format!("{{\"rustc\":{compiler},\"features\":\"[]\"}}"),
        )
        .unwrap();
        File::create(dir.join("fingerprint/invoked.timestamp")).unwrap();
        dir
    }
    fn inc(&self, n: u64) -> PathBuf {
        let dir = self.debug().join(format!("incremental/sample-{n:013}"));
        fs::create_dir_all(dir.join("s-test")).unwrap();
        fs::write(dir.join("s-test/dep-graph.bin"), [1; 256]).unwrap();
        dir
    }
    fn entries(&self) -> Vec<scan::Entry> {
        scan::inventory(
            &self.debug(),
            &scan::Lock::parse(&fs::read_to_string(self.0.join("Cargo.lock")).unwrap()),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn expiration_keeps_current_versions_compiler_and_unknown_files() {
    let f = Fixture::new();
    let obsolete = f.unit(1, 7, "1.0.0");
    let old_compiler = f.unit(2, 6, "2.0.0");
    let current = f.unit(3, 7, "2.0.0");
    let now = SystemTime::now();
    File::options()
        .write(true)
        .open(current.join("out/sample.d"))
        .unwrap()
        .set_modified(now + DAY)
        .unwrap();
    let protected = [
        "target/debug/argus.exe",
        "target/native-dev/runs/demo/argus.exe",
        "target/worktrees/demo/source.rs",
        "target/debug/build/sample/unrecognized/keep",
        "target/debug/incremental/sample-0000000000000/keep",
    ];
    for name in protected {
        let path = f.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "keep").unwrap();
    }
    let entries = f.entries();
    assert!(scan::plan(&entries, 0, now).is_empty());
    assert!(scan::plan(&entries, u64::MAX, now + 2 * DAY).is_empty());
    assert_eq!(scan::plan(&entries, 0, now + 2 * DAY).len(), 1);
    run(&f.0, "debug", u64::MAX, false, now + 16 * DAY).unwrap();
    assert!(obsolete.exists() && old_compiler.exists());
    run(&f.0, "debug", u64::MAX, true, now + 16 * DAY).unwrap();
    assert!(!obsolete.exists() && !old_compiler.exists());
    assert!(current.exists());
    for name in protected {
        assert_eq!(fs::read(f.0.join(name)).unwrap(), b"keep");
    }
}

#[test]
fn pressure_preserves_three_incremental_variants_and_work_in_progress() {
    let f = Fixture::new();
    for i in 0..5 {
        f.inc(i);
    }
    let writing = f.inc(6);
    fs::create_dir(writing.join("s-test-working")).unwrap();
    let entries = f.entries();
    assert_eq!(entries.len(), 5);
    let now = SystemTime::now() + DAY * 2;
    assert!(scan::plan(&entries, 5 * 256, now).is_empty());
    assert_eq!(scan::plan(&entries, 4 * 256, now).len(), 1);
    run(&f.0, "debug", 0, true, now).unwrap();
    assert_eq!(f.entries().len(), 3);
    assert!(writing.exists());
}

#[test]
fn active_cargo_locks_and_changed_files_prevent_removal() {
    let f = Fixture::new();
    let unit = f.unit(1, 123, "1.0.0");
    let old = SystemTime::now() + 15 * DAY;
    for name in [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"] {
        let lock = File::options()
            .read(true)
            .write(true)
            .open(f.debug().join(name))
            .unwrap();
        lock.try_lock().unwrap();
        run(&f.0, "debug", 0, true, old).unwrap();
        assert!(unit.exists());
    }
    let entry = f.entries().pop().unwrap();
    fs::write(unit.join("out/fresh.rlib"), "changed").unwrap();
    assert!(!reclaim(&f.0, "debug", &entry).unwrap());
    assert!(unit.exists());
    assert!(profile(&f.0, "../debug").is_none());
    fs::remove_file(f.debug().join(".cargo-build-lock")).unwrap();
    assert!(try_locks(&f.debug()).is_none());
}

#[test]
fn mapped_outputs_protect_the_entire_build_unit() {
    let f = Fixture::new();
    for (id, file) in [
        "macro.DLL",
        "build_script_build.exe",
        "libsample.so",
        "libsample.dylib",
    ]
    .into_iter()
    .enumerate()
    {
        let unit = f.unit(id as u64, 7, "1.0.0");
        fs::write(unit.join("out").join(file), "mapped").unwrap();
    }
    run(&f.0, "debug", 0, true, SystemTime::now() + DAY * 30).unwrap();
    assert_eq!(f.entries().len(), 4);
}

/// A unit of the repository's own package, last written `age` days ago.
struct Own<'a> {
    id: u64,
    age: u32,
    name: &'a str,
    features: &'a str,
    deps: &'a [u64],
    file: &'a str,
}

impl Own<'_> {
    /// The hash other units record for it.
    fn hash(id: u64) -> u64 {
        0x0102_0304_0506_0700 + id
    }

    fn write(&self, f: &Fixture, now: SystemTime) -> PathBuf {
        let dir = f.debug().join(format!("build/sample/{:016x}", self.id));
        let fingerprint = dir.join("fingerprint");
        fs::create_dir_all(&fingerprint).unwrap();
        fs::create_dir_all(dir.join("out")).unwrap();
        let deps: Vec<_> = self
            .deps
            .iter()
            .map(|id| format!("[1,\"dep\",false,{}]", Self::hash(*id)))
            .collect();
        let json = format!(
            "{{\"rustc\":7,\"features\":\"{}\",\"declared_features\":\"[]\",\"target\":1,\"profile\":2,\"path\":3,\"deps\":[{}],\"local\":[]}}",
            self.features,
            deps.join(",")
        );
        let hash: String = Self::hash(self.id)
            .to_le_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for (path, text) in [
            (dir.join("out/sample.d"), "lib: src\\lib.rs"),
            (dir.join("out").join(self.file), "output"),
            (fingerprint.join(format!("{}.json", self.name)), &json),
            (fingerprint.join(self.name), &hash),
            (fingerprint.join("invoked.timestamp"), ""),
        ] {
            fs::write(&path, text).unwrap();
        }
        set_age(&dir, now - DAY * self.age);
        dir
    }
}

fn set_age(path: &Path, time: SystemTime) {
    if path.is_dir() {
        for e in fs::read_dir(path).unwrap().flatten() {
            set_age(&e.path(), time);
        }
    }
    let mut options = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS, to open directories.
        options.write(true).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(path).unwrap().set_modified(time).unwrap();
}

fn superseded(f: &Fixture, budget: u64, now: SystemTime) -> Vec<u64> {
    let entries = f.entries();
    let planned = scan::plan(&entries, budget, now);
    assert!(planned.is_empty());
    let mut ids: Vec<_> = scan::superseded(&entries, &planned, budget, now)
        .iter()
        .map(|e| u64::from_str_radix(e.path.file_name().unwrap().to_str().unwrap(), 16).unwrap())
        .collect();
    ids.sort();
    ids
}

const LIB: Own = Own {
    id: 0,
    age: 0,
    name: "lib-sample",
    features: "[]",
    deps: &[],
    file: "libsample.rlib",
};

#[test]
fn superseded_builds_are_reported_and_never_removed() {
    let f = Fixture::new();
    let now = SystemTime::now();
    // Five builds of one thing, and a sixth with other features.
    let mut paths: Vec<_> = (1..=5)
        .map(|id| {
            let age = id as u32 * 4;
            Own { id, age, ..LIB }.write(&f, now)
        })
        .collect();
    let features = "[\\\"sign\\\"]";
    paths.push(
        Own {
            id: 6,
            age: 30,
            features,
            ..LIB
        }
        .write(&f, now),
    );
    // Within the budget only those past the age limit, over it all but three.
    assert_eq!(superseded(&f, u64::MAX, now), [4, 5]);
    Own {
        id: 7,
        age: 2,
        ..LIB
    }
    .write(&f, now);
    assert_eq!(superseded(&f, u64::MAX, now), [4, 5]);
    assert_eq!(superseded(&f, 0, now), [3, 4, 5]);
    run(&f.0, "debug", 0, true, now).unwrap();
    assert!(paths.iter().all(|path| path.exists()));
}

#[test]
fn superseded_builds_leave_out_what_is_recent_loaded_or_still_a_dependency() {
    let f = Fixture::new();
    let now = SystemTime::now();
    let several = |first: u64, age: u32, name: &'static str, file: &'static str| {
        for id in first..first + 5 {
            let age = age + (id - first) as u32;
            Own {
                id,
                age,
                name,
                file,
                ..LIB
            }
            .write(&f, now);
        }
    };
    several(0x10, 20, "lib-sample", "libsample.rlib");
    several(0x20, 20, "bin-sample", "sample.exe");
    several(0x30, 20, "lib-macro", "macro.dll");
    several(0x40, 20, "build-script-build-script-build", "build.exe");
    several(0x50, 0, "test-lib-sample", "sample-test.exe");
    // All five from today: more than three, but someone is working on them.
    for id in 0x50..0x55 {
        set_age(&f.debug().join(format!("build/sample/{id:016x}")), now);
    }
    assert_eq!(superseded(&f, 0, now), [0x13, 0x14, 0x23, 0x24]);
    // A kept program needs the older library, and that one an older still.
    Own {
        id: 0x13,
        age: 23,
        deps: &[0x14],
        ..LIB
    }
    .write(&f, now);
    Own {
        id: 0x20,
        age: 20,
        name: "bin-sample",
        file: "sample.exe",
        deps: &[0x13],
        ..LIB
    }
    .write(&f, now);
    assert_eq!(superseded(&f, 0, now), [0x23, 0x24]);
}
