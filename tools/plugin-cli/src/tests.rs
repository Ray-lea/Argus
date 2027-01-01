use super::{plain, run};
use std::path::{Path, PathBuf};

/// A folder of its own for one test, gone when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        argus_view_logic::catalog::register();
        let path = std::env::temp_dir().join(format!("argus-plugin-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn command(words: &[&str], file: &Path) -> (u8, String) {
    let mut args: Vec<_> = words.iter().map(|word| (*word).to_owned()).collect();
    args.push(file.to_str().unwrap().to_owned());
    let mut out = String::new();
    (run(&args, &mut out), out)
}

#[test]
fn a_new_plugin_passes_every_command() {
    let folder = Folder::new("new");
    let file = folder.file("nl-NL.argusplugin");
    assert_eq!(command(&["new"], &file).0, 0);
    // What is there is not overwritten.
    assert_eq!(command(&["new"], &file).0, 1);
    for words in [&["check"][..], &["stats"], &["sync"], &["sync", "--accept"]] {
        let before = std::fs::read(&file).unwrap();
        assert_eq!(command(words, &file).0, 0, "{words:?}");
        // Nothing to bring up to date yet.
        assert_eq!(std::fs::read(&file).unwrap(), before, "{words:?}");
    }
}

#[test]
fn a_refused_text_and_a_refused_file_fail_the_check() {
    let folder = Folder::new("refused");
    let file = folder.file("nl-NL.argusplugin");
    assert_eq!(command(&["new"], &file).0, 0);
    let text = std::fs::read_to_string(&file).unwrap();
    // The first text without a placeholder, given a mark to style it that
    // the English text lacks.
    let line = text
        .lines()
        .find(|line| line.contains(": [\"\", ") && !line.contains(['{', '<']))
        .unwrap();
    let filled = line.replacen("[\"\"", "[\"<b>Voorbeeld</b>\"", 1);
    std::fs::write(&file, text.replacen(line, &filled, 1)).unwrap();
    let (code, out) = command(&["check"], &file);
    assert_eq!(code, 1);
    assert!(out.contains("refused "), "{out}");
    assert!(!out.contains("Voorbeeld"), "{out}");

    std::fs::write(&file, "{").unwrap();
    assert_eq!(command(&["check"], &file).0, 1);
    assert_eq!(command(&["sync"], &file).0, 1);
    // A file that cannot be read is left as it is.
    assert_eq!(std::fs::read(&file).unwrap(), b"{");
}

#[test]
fn wrong_use_is_told_apart_from_a_refusal() {
    let folder = Folder::new("use");
    assert_eq!(command(&["publish"], &folder.file("a")).0, 2);
    assert_eq!(command(&["new", "a"], &folder.file("b")).0, 2);
    assert_eq!(command(&["check", "--accept"], &folder.file("a")).0, 2);
    assert_eq!(command(&["new"], &folder.file("notatag!.argusplugin")).0, 1);
    assert_eq!(run(&[], &mut String::new()), 2);
    assert_eq!(run(&["check".into()], &mut String::new()), 2);
    assert_eq!(run(&["--help".into()], &mut String::new()), 0);
}

#[test]
fn nothing_shown_can_move_the_cursor_or_hide() {
    assert_eq!(plain("a\u{1b}[2Kb\u{202e}c"), "a\\u{1b}[2Kb\\u{202e}c");
    assert_eq!(plain("Nederlands"), "Nederlands");
}
