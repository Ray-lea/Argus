//! Probable duplicates among startup items: the same program listed twice,
//! for example from two version folders of one updater.

use std::collections::HashMap;

/// The parts of a startup item that duplicate detection compares.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub name: &'a str,
    /// The executable the command runs, when it could be resolved.
    pub path: Option<&'a str>,
    pub publisher: Option<&'a str>,
}

/// For each entry, the index of an entry that is probably the same program.
///
/// Two entries are probable duplicates when
/// - their names and publishers are equal, ignoring case, and the publisher
///   is known; or
/// - their executables are the same file once version folders
///   (`…\Updater\1.3.36\Updater.exe`) are left out of the path.
///
/// Of a group of several, the first entry names the second and every later
/// entry names the first, so each member of the group references another.
pub fn probable_duplicates(entries: &[Entry<'_>]) -> Vec<Option<usize>> {
    // Entries joined by either rule form one group: a duplicate of a duplicate
    // is a duplicate too. The earliest index stays the root, so groups keep
    // the order of the list.
    let mut parent: Vec<usize> = (0..entries.len()).collect();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut by_path: HashMap<String, usize> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some(key) = name_key(entry) {
            join(&mut parent, &mut by_name, key, index);
        }
        if let Some(key) = path_key(entry) {
            join(&mut parent, &mut by_path, key, index);
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
    for index in 0..entries.len() {
        let group = root(&mut parent, index);
        groups[group].push(index);
    }
    let mut links = vec![None; entries.len()];
    for group in groups.iter().filter(|group| group.len() > 1) {
        links[group[0]] = Some(group[1]);
        for &index in &group[1..] {
            links[index] = Some(group[0]);
        }
    }
    links
}

fn root(parent: &mut [usize], index: usize) -> usize {
    let mut index = index;
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

fn join(parent: &mut [usize], seen: &mut HashMap<String, usize>, key: String, index: usize) {
    match seen.get(&key) {
        Some(&earlier) => {
            let (a, b) = (root(parent, earlier), root(parent, index));
            let (earlier, later) = if a < b { (a, b) } else { (b, a) };
            parent[later] = earlier;
        }
        None => {
            seen.insert(key, index);
        }
    }
}

/// A name and a known publisher, which together identify a program.
fn name_key(entry: &Entry<'_>) -> Option<String> {
    let name = entry.name.trim();
    let publisher = entry.publisher?.trim();
    if name.is_empty() || publisher.is_empty() {
        return None;
    }
    Some(format!(
        "{}\u{1f}{}",
        name.to_lowercase(),
        publisher.to_lowercase()
    ))
}

/// An executable path without its version folders, which identifies a program
/// across its updates.
fn path_key(entry: &Entry<'_>) -> Option<String> {
    let path = entry.path?.trim();
    if path.is_empty() {
        return None;
    }
    let normalized = path.replace('/', "\\");
    let mut parts = normalized
        .split('\\')
        .filter(|part| !part.is_empty() && *part != ".");
    let file = parts.next_back()?;
    let mut key = parts
        .filter(|part| !is_version(part))
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("\\");
    if !key.is_empty() {
        key.push('\\');
    }
    key.push_str(&file.to_lowercase());
    Some(key)
}

/// Whether a path component is a version folder (`1.3.36`, `v2`,
/// `120.0.6099.109`): digits, with a dot or a leading `v` to tell it from a
/// name such as `64` or `Python312`.
fn is_version(part: &str) -> bool {
    let (rest, explicit) = match part.strip_prefix(['v', 'V']) {
        Some(rest) => (rest, true),
        None => (part, false),
    };
    let (mut digits, mut dot) = (false, false);
    for c in rest.chars() {
        match c {
            '0'..='9' => digits = true,
            '.' => dot = true,
            '-' | '_' => {}
            _ => return false,
        }
    }
    digits && (dot || explicit)
}

#[cfg(test)]
mod tests {
    use super::{Entry, probable_duplicates};

    fn entry<'a>(name: &'a str, path: Option<&'a str>, publisher: Option<&'a str>) -> Entry<'a> {
        Entry {
            name,
            path,
            publisher,
        }
    }

    #[test]
    fn the_same_name_and_publisher_reference_each_other() {
        let items = [
            entry("Google Updater (x64)", None, Some("Google LLC")),
            entry("Google Updater (x64)", None, Some("Google LLC")),
        ];
        assert_eq!(probable_duplicates(&items), [Some(1), Some(0)]);
    }

    #[test]
    fn a_name_alone_is_not_enough() {
        let items = [
            entry("Update", None, None),
            entry("Update", None, None),
            entry("Update", None, Some("Contoso")),
            entry("Update", None, Some("Northwind")),
        ];
        assert_eq!(probable_duplicates(&items), [None, None, None, None]);
    }

    #[test]
    fn the_same_executable_across_version_folders_is_a_duplicate() {
        let items = [
            entry(
                "Updater",
                Some(r"C:\Program Files\Contoso\Updater\1.2.3\updater.exe"),
                None,
            ),
            entry(
                "Contoso Update",
                Some(r"C:\Program Files\Contoso\Updater\2.0\updater.exe"),
                Some("Contoso"),
            ),
        ];
        assert_eq!(probable_duplicates(&items), [Some(1), Some(0)]);
    }

    #[test]
    fn paths_differing_beyond_the_version_folder_are_not_duplicates() {
        let items = [
            entry(
                "Updater",
                Some(r"C:\Program Files\Contoso\Updater\1.2.3\updater.exe"),
                None,
            ),
            entry(
                "Updater",
                Some(r"C:\Program Files\Contoso\Helper\1.2.3\updater.exe"),
                None,
            ),
            entry(
                "Updater",
                Some(r"C:\Program Files\Contoso\Updater\1.2.3\setup.exe"),
                None,
            ),
        ];
        assert_eq!(probable_duplicates(&items), [None, None, None]);
    }

    #[test]
    fn a_version_folder_needs_a_dot_or_a_v() {
        let items = [
            entry("Tool", Some(r"C:\App\64\tool.exe"), None),
            entry("Tool", Some(r"C:\App\32\tool.exe"), None),
            entry("Tool", Some(r"C:\App\Python312\tool.exe"), None),
            entry("Tool", Some(r"C:\App\v2\tool.exe"), None),
            entry("Tool", Some(r"C:\App\2.0\tool.exe"), None),
        ];
        assert_eq!(
            probable_duplicates(&items),
            [None, None, None, Some(4), Some(3)]
        );
    }

    #[test]
    fn case_slashes_and_dot_components_do_not_matter() {
        let items = [
            entry("Tool", Some("C:/Tools/./1.0/tool.exe"), None),
            entry("Tool", Some(r"c:\tools\1.0\TOOL.EXE"), None),
        ];
        assert_eq!(probable_duplicates(&items), [Some(1), Some(0)]);
    }

    #[test]
    fn a_group_of_three_all_reference_another() {
        let items = [
            entry("Tool", None, Some("Contoso")),
            entry("Tool", None, Some("Contoso")),
            entry("Tool", None, Some("Contoso")),
        ];
        assert_eq!(probable_duplicates(&items), [Some(1), Some(0), Some(0)]);
    }

    #[test]
    fn either_rule_joins_an_entry_to_the_group() {
        let items = [
            entry("Tool", Some(r"C:\A\1.0\tool.exe"), Some("Contoso")),
            entry("Tool", Some(r"C:\B\1.0\other.exe"), Some("Contoso")),
            entry("Other", Some(r"C:\B\2.0\other.exe"), None),
        ];
        assert_eq!(probable_duplicates(&items), [Some(1), Some(0), Some(0)]);
    }

    #[test]
    fn an_empty_list_has_no_duplicates() {
        assert_eq!(probable_duplicates(&[]), Vec::<Option<usize>>::new());
        assert_eq!(
            probable_duplicates(&[entry("Tool", Some(" "), Some(" "))]),
            [None]
        );
    }
}
