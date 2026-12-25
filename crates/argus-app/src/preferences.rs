//! Native interface preferences, stored atomically alongside application settings.
//!
//! `preferences.json` stores `{"values": {key: value}, "window": placement}`
//! and preserves other top-level fields.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
    sync::Mutex,
};
pub type Preferences = BTreeMap<String, Value>;
static WRITE: Mutex<()> = Mutex::new(());

/// The window's normal (restored) bounds in screen pixels and whether it was
/// maximized.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub rect: [i32; 4],
    pub maximized: bool,
}

impl WindowPlacement {
    /// Plausible bounds: negative coordinates are fine (a monitor left of or
    /// above the primary one), corrupt or degenerate sizes are not.
    pub fn valid(self) -> bool {
        let [left, top, right, bottom] = self.rect;
        self.rect.iter().all(|v| v.abs_diff(0) <= 100_000)
            && (100..=32_768).contains(&(i64::from(right) - i64::from(left)))
            && (100..=32_768).contains(&(i64::from(bottom) - i64::from(top)))
    }
}

/// What the file holds.
enum Contents {
    /// No file, or one JSON object.
    Intact(Map<String, Value>),
    /// A whole JSON object, `end` bytes long, with something after it: what
    /// two writes sharing one temporary file left before each write had its
    /// own (`crate::staging`): the later, shorter content, then the end of
    /// the longer one. The object is the later write, complete.
    Trailing {
        root: Map<String, Value>,
        end: usize,
    },
    /// Nothing that starts with a JSON object.
    Unreadable,
}

fn parse(bytes: &[u8]) -> (Contents, usize) {
    let contents = match serde_json::from_slice(bytes) {
        Ok(root) => Contents::Intact(root),
        Err(_) => {
            let mut values =
                serde_json::Deserializer::from_slice(bytes).into_iter::<Map<String, Value>>();
            match values.next() {
                Some(Ok(root)) => Contents::Trailing {
                    root,
                    end: values.byte_offset(),
                },
                _ => Contents::Unreadable,
            }
        }
    };
    (contents, bytes.len())
}

fn read_contents(path: &Path) -> io::Result<(Contents, usize)> {
    match fs::read(path) {
        Ok(bytes) => Ok(parse(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Contents::Intact(Map::new()), 0)),
        Err(e) => Err(e),
    }
}

/// The file's top-level object; a missing file is an empty one. The object
/// a damaged file starts with is read as the file; one that starts with none
/// is an error.
fn read_root(path: &Path) -> io::Result<Map<String, Value>> {
    match read_contents(path)?.0 {
        Contents::Intact(root) | Contents::Trailing { root, .. } => Ok(root),
        Contents::Unreadable => Err(io::Error::other("preferences file is not a JSON object")),
    }
}

/// Copies a damaged file to `preferences.json.bad` before the write that
/// repairs it, and gives what the write starts from: the object the file
/// starts with, or nothing. The file is not written over unless the copy is
/// made.
fn keep_aside(path: &Path, contents: Contents, len: usize) -> io::Result<Map<String, Value>> {
    let aside = path.with_extension("json.bad");
    if let Err(error) = fs::copy(path, &aside) {
        argus_core::diagnostics::warn(
            "preserve damaged preferences",
            format!(
                "{}; source={}; destination={}",
                argus_core::diagnostics::io(&error),
                argus_core::diagnostics::path(path),
                argus_core::diagnostics::path(&aside)
            ),
        );
        return Err(error);
    }
    let (root, found) = match contents {
        Contents::Intact(root) => return Ok(root),
        Contents::Trailing { root, end } => (
            root,
            format!("an object of {end} bytes followed by {} more", len - end),
        ),
        Contents::Unreadable => (Map::new(), "no JSON object".to_owned()),
    };
    log::warn!(
        "preferences: {len} bytes, {found}; kept as {}, {}",
        argus_core::diagnostics::path(&aside),
        if root.is_empty() {
            "starting from defaults"
        } else {
            "keeping the object"
        }
    );
    Ok(root)
}

fn values_of(root: &Map<String, Value>) -> Preferences {
    match root.get("values") {
        Some(Value::Object(values)) => values.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        _ => Preferences::new(),
    }
}

pub fn load(path: &Path) -> io::Result<Preferences> {
    read_root(path).map(|root| values_of(&root))
}

/// The saved window placement, if any and plausible.
pub fn window(path: &Path) -> Option<WindowPlacement> {
    let root = read_root(path).ok()?;
    serde_json::from_value::<WindowPlacement>(root.get("window")?.clone())
        .ok()
        .filter(|p| p.valid())
}

fn save(path: &Path, root: &Map<String, Value>) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("preference directory missing"))?;
    fs::create_dir_all(parent)?;
    let (temp, mut file) = crate::staging::create(path)?;
    let write = (|| -> io::Result<()> {
        file.write_all(&serde_json::to_vec_pretty(root)?)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(error) = write {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

/// Reads, changes and replaces the file under the write lock. A damaged file
/// is copied aside first, and never written over without that copy.
fn update(
    path: &Path,
    change: impl FnOnce(&mut Preferences, &mut Map<String, Value>),
) -> io::Result<()> {
    let _lock = WRITE.lock().unwrap();
    let mut root = match read_contents(path)? {
        (Contents::Intact(root), _) => root,
        (damaged, len) => keep_aside(path, damaged, len)?,
    };
    let mut values = values_of(&root);
    change(&mut values, &mut root);
    root.insert("values".into(), Value::Object(values.into_iter().collect()));
    save(path, &root)
}

pub fn set(path: &Path, key: String, value: Value) -> io::Result<()> {
    set_many(path, vec![(key, value)])
}
/// Whether `key` can name a preference.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 1024
}
/// Stores several preferences with one atomic replacement, in order: a later
/// entry for the same key wins.
pub fn set_many(path: &Path, entries: Vec<(String, Value)>) -> io::Result<()> {
    apply(
        path,
        entries
            .into_iter()
            .map(|(key, value)| (key, Some(value)))
            .collect(),
    )
}
/// Stores and removes preferences with one atomic replacement, in order: a
/// later entry for the same key wins, and `None` removes the key, so that it
/// reads as its default again.
pub fn apply(path: &Path, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
    if entries.iter().any(|(key, _)| !valid_key(key)) {
        return Err(io::Error::other("invalid preference key"));
    }
    update(path, |values, _| {
        for (key, value) in entries {
            match value {
                Some(value) => values.insert(key, value),
                None => values.remove(&key),
            };
        }
    })
}
/// File-backed store for `preferences.json` on desktop hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePreferenceStore {
    path: std::path::PathBuf,
}

impl FilePreferenceStore {
    pub fn new(path: std::path::PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> io::Result<Preferences> {
        load(&self.path)
    }

    pub fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
        apply(&self.path, entries)
    }

    pub fn window(&self) -> Option<WindowPlacement> {
        window(&self.path)
    }

    pub fn save_window(&self, placement: WindowPlacement) -> io::Result<()> {
        save_window(&self.path, placement)
    }

    pub fn valid_key(key: &str) -> bool {
        valid_key(key)
    }
}

/// Saves the window placement, keeping the values.
pub fn save_window(path: &Path, placement: WindowPlacement) -> io::Result<()> {
    if !placement.valid() || window(path) == Some(placement) {
        return Ok(());
    }
    update(path, |_, root| {
        root.insert(
            "window".into(),
            serde_json::to_value(placement).unwrap_or(Value::Null),
        );
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("argus-pref-{}-{name}.json", std::process::id()))
    }
    #[test]
    fn updates_preserve_other_preferences() {
        let file = path("preserve");
        let _ = fs::remove_file(&file);
        set(&file, "navPosition".into(), "side".into()).unwrap();
        set(
            &file,
            "rowMarks.services".into(),
            serde_json::json!({"service":{"note":"note","pinned":true}}),
        )
        .unwrap();
        assert_eq!(load(&file).unwrap()["navPosition"], "side");
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn removed_preferences_leave_the_others() {
        let file = path("remove");
        let _ = fs::remove_file(&file);
        set(&file, "navPosition".into(), "side".into()).unwrap();
        set(&file, "historyRange".into(), "7d".into()).unwrap();
        apply(
            &file,
            vec![
                ("historyRange".into(), None),
                ("missing".into(), None),
                ("view".into(), Some("list".into())),
            ],
        )
        .unwrap();
        let values = load(&file).unwrap();
        assert!(!values.contains_key("historyRange") && !values.contains_key("missing"));
        assert_eq!(
            (&values["navPosition"], &values["view"]),
            (&"side".into(), &"list".into())
        );
        fs::remove_file(file).unwrap();
    }
    /// What two writes sharing one temporary file left: the later content,
    /// whole, then the end of the longer earlier one.
    #[test]
    fn a_file_with_the_end_of_a_longer_one_after_it_is_repaired() {
        let file = path("trailing");
        let aside = file.with_extension("json.bad");
        let _ = fs::remove_file(&aside);
        let damaged = concat!(
            "{\n  \"values\": {\n    \"view\": \"apps\"\n  },\n",
            "  \"window\": {\n    \"rect\": [\n      2747,\n      400,\n      4151,\n      1322\n",
            "    ],\n    \"maximized\": false\n  }\n}",
            "2747,\n      400,\n      4151,\n      1322\n    ],\n",
            "    \"maximized\": false\n  }\n}"
        );
        fs::write(&file, damaged).unwrap();
        // Read as the object it starts with, before any write.
        assert_eq!(load(&file).unwrap()["view"], "apps");
        let placement = WindowPlacement {
            rect: [2747, 400, 4151, 1322],
            maximized: false,
        };
        assert_eq!(window(&file), Some(placement));
        set(&file, "page".into(), "services".into()).unwrap();
        let repaired: Map<String, Value> =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(repaired["values"]["view"], "apps");
        assert_eq!(repaired["values"]["page"], "services");
        assert_eq!(window(&file), Some(placement));
        assert_eq!(fs::read(&aside).unwrap(), damaged.as_bytes());
        fs::remove_file(file).unwrap();
        fs::remove_file(aside).unwrap();
    }
    #[test]
    fn a_file_without_an_object_is_kept_aside_and_started_over() {
        let file = path("broken");
        let aside = file.with_extension("json.bad");
        let _ = fs::remove_file(&aside);
        fs::write(&file, b"{broken").unwrap();
        assert!(load(&file).is_err());
        set(&file, "view".into(), "list".into()).unwrap();
        let values = load(&file).unwrap();
        assert_eq!((values.len(), &values["view"]), (1, &"list".into()));
        assert_eq!(fs::read(&aside).unwrap(), b"{broken");
        fs::remove_file(file).unwrap();
        fs::remove_file(aside).unwrap();
    }
    #[test]
    fn a_damaged_file_is_not_written_over_unless_kept_aside() {
        let file = path("unkept");
        let aside = file.with_extension("json.bad");
        let _ = fs::remove_dir_all(&aside);
        // A folder in the copy's place: the copy fails.
        fs::create_dir_all(&aside).unwrap();
        fs::write(&file, b"{broken").unwrap();
        assert!(set(&file, "view".into(), "list".into()).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"{broken");
        fs::remove_file(file).unwrap();
        fs::remove_dir_all(aside).unwrap();
    }
    #[test]
    fn a_save_leaves_no_temporary_file() {
        let directory = path("staging");
        let _ = fs::remove_dir_all(&directory);
        let file = directory.join("preferences.json");
        set(&file, "view".into(), "list".into()).unwrap();
        save_window(
            &file,
            WindowPlacement {
                rect: [10, 20, 900, 700],
                maximized: false,
            },
        )
        .unwrap();
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn the_layout_of_earlier_releases_is_read_and_kept() {
        let file = path("release");
        fs::write(
            &file,
            br#"{"values":{"sort":{"key":"mem","desc":false}},"window":{"rect":[-1500,40,-200,850],"maximized":true}}"#,
        )
        .unwrap();
        assert_eq!(load(&file).unwrap()["sort"]["key"], "mem");
        set(&file, "page".into(), "services".into()).unwrap();
        let rect = WindowPlacement {
            rect: [-1500, 40, -200, 850],
            maximized: true,
        };
        assert_eq!(window(&file), Some(rect));
        assert_eq!(load(&file).unwrap()["page"], "services");
        let moved = WindowPlacement {
            rect: [10, 20, 900, 700],
            maximized: false,
        };
        save_window(&file, moved).unwrap();
        assert_eq!(window(&file), Some(moved));
        assert_eq!(load(&file).unwrap()["sort"]["key"], "mem");
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn geometry_rejects_corruption_and_preserves_negative_monitor_coordinates() {
        let placement = |rect| WindowPlacement {
            rect,
            maximized: false,
        };
        assert!(placement([-1600, 30, -300, 800]).valid());
        assert!(!placement([i32::MIN, 0, i32::MAX, 800]).valid());
        assert!(!placement([0, 0, 0, 800]).valid());
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;

    #[test]
    fn fuzz_preferences_file() {
        argus_fuzz::Fuzz::new(
            "app-preferences",
            [
                &br#"{"values":{"page":"history","processes.columns":["cpu"]},"window":{"rect":[-1920,0,-20,1040],"maximized":true}}"#[..],
                br#"{"values":{},"window":null,"other":[1]}{"values""#,
                br#"{"page":"history","rect":[0,0,100,100]}"#,
            ],
        )
        .json()
        .words(&["-2147483648", "2147483647", "null", "{", "}"])
        .run(|input| {
            let (contents, _) = parse(input);
            let root = match contents {
                Contents::Intact(root) => root,
                Contents::Trailing { root, end } => {
                    assert!(end <= input.len());
                    root
                }
                Contents::Unreadable => return,
            };
            std::hint::black_box(values_of(&root));
            let window = root
                .get("window")
                .and_then(|w| serde_json::from_value::<WindowPlacement>(w.clone()).ok());
            std::hint::black_box(window.is_some_and(WindowPlacement::valid));
        });
    }
}
