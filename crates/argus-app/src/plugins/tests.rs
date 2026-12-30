use super::*;
use argus_plugin::KeyClass;
use std::fs;

struct Host;

impl Catalog for Host {
    fn english(&self, key: &str) -> Option<&str> {
        match key {
            "page" => Some("Page"),
            "delete" => Some("Delete"),
            _ => None,
        }
    }
    fn class(&self, key: &str) -> KeyClass {
        if key == "page" {
            KeyClass::Open
        } else {
            KeyClass::Protected
        }
    }
    fn keys(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(["page", "delete"].into_iter())
    }
    fn has_language(&self, tag: &str) -> bool {
        Locale::ALL.iter().any(|locale| locale.tag() == tag)
    }
}

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("argus-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> PluginStore {
        PluginStore::new(&self.0.join("dev.argus.test"))
    }
    fn kept(&self) -> PathBuf {
        self.0
            .join("dev.argus.test")
            .join("plugins")
            .join("language")
    }
    /// A plugin file as the user has one.
    fn file(&self, id: &str, version: &str, text: &str) -> PathBuf {
        let path = self.0.join(format!("{id}-{version}.argusplugin"));
        let texts = format!(r#"{{"page":["{text}",""],"delete":["Behouden",""]}}"#);
        fs::write(
            &path,
            format!(
                r#"{{"argusPlugin":1,"kind":"language","id":"{id}","version":"{version}","name":"Nederlands",
"authors":["Contoso"],"license":"MIT","catalog":"0.9.2","language":{{"tag":"nl-NL","fallback":"de-DE"}},
"texts":{texts}}}"#
            ),
        )
        .unwrap();
        path
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_plugin_is_kept_updated_and_removed() {
    let place = Place::new("round");
    let store = place.store();
    assert!(store.list(&Host).unwrap().is_empty());
    assert!(matches!(
        store.load("contoso.nl", &Host),
        Err(PluginFailure::Missing)
    ));
    // Looking makes nothing.
    assert!(!place.0.join("dev.argus.test").exists());

    for (version, text) in [("1.0.0", "Pagina"), ("1.1.0", "Blad")] {
        let candidate = read_file(&place.file("contoso.nl", version, text), &Host).unwrap();
        store.add(&candidate).unwrap();
        let plugin = store.load("contoso.nl", &Host).unwrap();
        assert_eq!(plugin.manifest.version, version);
        assert_eq!(plugin.fallback, Locale::DeDe);
        assert_eq!(plugin.overlay.tag(), "nl-NL");
        // What it says of a protected text is dropped, not refused.
        assert_eq!((plugin.report.used, plugin.report.protected), (1, 1));
    }
    let listed = store.list(&Host).unwrap();
    assert_eq!(listed.len(), 1);
    // The name says nothing of the plugin's, and no other file is there.
    assert_eq!(listed[0].file, kept_name("contoso.nl"));
    assert!(is_kept_name(&listed[0].file));
    assert_eq!(fs::read_dir(place.kept()).unwrap().count(), 1);

    store.remove(&listed[0].file).unwrap();
    assert!(store.list(&Host).unwrap().is_empty());
}

#[test]
fn a_damaged_file_is_listed_and_can_be_removed() {
    let place = Place::new("damaged");
    let store = place.store();
    let candidate = read_file(&place.file("contoso.nl", "1.0.0", "Pagina"), &Host).unwrap();
    store.add(&candidate).unwrap();
    let path = place.kept().join(kept_name("contoso.nl"));
    fs::write(&path, b"{").unwrap();
    assert!(matches!(
        store.load("contoso.nl", &Host),
        Err(PluginFailure::Invalid(_))
    ));
    let listed = store.list(&Host).unwrap();
    assert!(matches!(listed[0].plugin, Err(PluginFailure::Invalid(_))));
    store.remove(&listed[0].file).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_file_under_a_name_of_its_own_is_not_used() {
    let place = Place::new("foreign");
    let store = place.store();
    let source = place.file("contoso.nl", "1.0.0", "Pagina");
    store.add(&read_file(&source, &Host).unwrap()).unwrap();
    // Another plugin's name, and names Argus does not make.
    fs::copy(&source, place.kept().join(kept_name("contoso.other"))).unwrap();
    fs::copy(&source, place.kept().join("nl.argusplugin")).unwrap();
    assert_eq!(store.list(&Host).unwrap().len(), 1);
    assert!(matches!(
        store.load("contoso.other", &Host),
        Err(PluginFailure::Missing)
    ));
    for name in ["nl.argusplugin", "../settings.json", "", "settings.json"] {
        assert!(matches!(store.remove(name), Err(PluginFailure::Missing)));
    }
    assert!(place.kept().join("nl.argusplugin").exists());
}

/// The user may keep Argus's data folder on another drive, behind a link.
#[test]
fn a_moved_data_folder_is_used_and_a_link_inside_it_is_refused() {
    #[cfg(windows)]
    use folder::tests::junction as link;
    #[cfg(windows)]
    use fs::remove_dir as unlink;
    #[cfg(not(windows))]
    use fs::remove_file as unlink;
    #[cfg(not(windows))]
    let link = |link: &Path, target: &Path| std::os::unix::fs::symlink(target, link).unwrap();

    let place = Place::new("moved");
    let moved = place.0.join("moved");
    fs::create_dir(&moved).unwrap();
    let own = place.0.join("dev.argus.test");
    link(&own, &moved);
    let store = place.store();
    assert!(store.list(&Host).unwrap().is_empty());
    let source = place.file("contoso.nl", "1.0.0", "Pagina");
    store.add(&read_file(&source, &Host).unwrap()).unwrap();
    let language = moved.join("plugins").join("language");
    assert!(language.join(kept_name("contoso.nl")).exists());
    assert!(store.load("contoso.nl", &Host).is_ok());
    let listed = store.list(&Host).unwrap();
    store.remove(&listed[0].file).unwrap();
    assert!(store.list(&Host).unwrap().is_empty());

    fs::remove_dir(&language).unwrap();
    let elsewhere = place.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    link(&language, &elsewhere);
    assert!(matches!(store.list(&Host), Err(PluginFailure::Linked)));
    let candidate = read_file(&source, &Host).unwrap();
    assert!(matches!(store.add(&candidate), Err(PluginFailure::Linked)));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    unlink(&language).unwrap();
    unlink(&own).unwrap();
}

#[test]
fn an_id_from_the_settings_is_not_trusted() {
    let place = Place::new("ids");
    let store = place.store();
    for id in ["", "..", "a/b", "C:\\x", "Contoso.NL", "contoso.nl\0"] {
        assert!(matches!(store.load(id, &Host), Err(PluginFailure::Missing)));
    }
}

#[test]
fn there_is_a_limit_and_an_update_still_fits() {
    let place = Place::new("full");
    let store = place.store();
    let first = read_file(&place.file("contoso.nl0", "1.0.0", "Pagina"), &Host).unwrap();
    store.add(&first).unwrap();
    for index in 1..MAX_PLUGINS {
        fs::write(
            place.kept().join(kept_name(&format!("contoso.nl{index}"))),
            b"{",
        )
        .unwrap();
    }
    store.add(&first).unwrap();
    let one_more = read_file(&place.file("contoso.nl64", "1.0.0", "Pagina"), &Host).unwrap();
    assert!(matches!(store.add(&one_more), Err(PluginFailure::Full)));
}

#[test]
fn an_oversized_file_is_refused_without_reading_it_whole() {
    let place = Place::new("large");
    let path = place.0.join("large.argusplugin");
    let file = fs::File::create(&path).unwrap();
    file.set_len(8 << 30).unwrap();
    assert!(matches!(
        read_file(&path, &Host),
        Err(PluginFailure::Invalid(PluginError::TooLarge))
    ));
    assert!(matches!(
        read_file(&place.0, &Host),
        Err(PluginFailure::Io(_))
    ));
}

#[test]
fn a_template_is_written_whole_and_read_back() {
    let place = Place::new("template");
    let path = place.0.join("nl-NL.argusplugin");
    let tag = argus_plugin::LanguageTag::parse("nl-NL").unwrap();
    write_file(&path, &template(&tag, "0.9.2", &Host)).unwrap();
    let candidate = read_file(&path, &Host).unwrap();
    assert_eq!(candidate.plugin.manifest.tag.as_str(), "nl-NL");
    assert_eq!(candidate.plugin.report.used, 0);
    // What was there is replaced, and nothing else is left beside it.
    write_file(&path, "{}").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    assert_eq!(fs::read_dir(&place.0).unwrap().count(), 1);
}

#[test]
fn a_kept_plugin_is_handed_out_with_todays_texts() {
    let place = Place::new("updated");
    let store = place.store();
    let file = place.file("contoso.nl", "1.0.0", "Pagina");
    store.add(&read_file(&file, &Host).unwrap()).unwrap();
    let text = store.updated("contoso.nl", "9.9.9", &Host).unwrap();
    let plugin = Plugin::read(text.as_bytes(), &Host).unwrap();
    assert_eq!(plugin.manifest.catalog, "9.9.9");
    assert_eq!(plugin.report.used, 1);
    // A text the plugin may not replace is not handed on.
    assert!(!text.contains("Behouden"));
    for id in ["contoso.other", "../contoso.nl", ""] {
        assert!(matches!(
            store.updated(id, "9.9.9", &Host),
            Err(PluginFailure::Missing)
        ));
    }
    let listed = store.list(&Host).unwrap();
    assert!(listed[0].is("contoso.nl") && !listed[0].is("contoso.other"));
}

#[test]
fn what_a_write_cut_short_left_goes_once_it_is_old() {
    let place = Place::new("sweep");
    let store = place.store();
    let candidate = read_file(&place.file("contoso.nl", "1.0.0", "Pagina"), &Host).unwrap();
    store.add(&candidate).unwrap();
    let kept = kept_name("contoso.nl");
    let left = |name: String, age| {
        let path = place.kept().join(name);
        let file = fs::File::create_new(&path).unwrap();
        file.set_modified(std::time::SystemTime::now() - age)
            .unwrap();
        path
    };
    let old = left(format!("{kept}.1-0.tmp"), STALE * 2);
    let young = left(format!("{kept}.2-0.tmp"), STALE / 2);
    let other = left("notes.1-0.tmp".into(), STALE * 2);
    store.add(&candidate).unwrap();
    assert!(!old.exists());
    // It may be being written, or is not Argus's.
    assert!(young.exists() && other.exists());
    assert_eq!(store.list(&Host).unwrap().len(), 1);
}
