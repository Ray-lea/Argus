//! A host with a handful of texts.
use argus_plugin::{Catalog, KeyClass};

pub struct Host(pub &'static [(&'static str, &'static str)]);

pub const HOST: Host = Host(&[
    ("page.processes", "Processes"),
    ("page.end", "End {name}?"),
    ("page.rich", "<b>Argus</b> is <link>free</link>"),
    ("rows.one", "{count} row"),
    ("rows.other", "{count} rows"),
    // One text for all numbers, where another language may need several.
    ("bytes", "{count} bytes"),
    ("months", "Jan Feb Mar"),
    ("danger.confirm", "Run anyway"),
    // Not a plural message, though its last part is a form's name.
    ("group.other", "Other"),
]);

impl Catalog for Host {
    fn english(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(known, _)| *known == key)
            .map(|(_, text)| *text)
    }
    fn class(&self, key: &str) -> KeyClass {
        if key.starts_with("danger.") {
            KeyClass::Protected
        } else {
            KeyClass::Open
        }
    }
    fn keys(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(self.0.iter().map(|(key, _)| *key))
    }
    fn has_language(&self, tag: &str) -> bool {
        matches!(tag, "en-US" | "zh-CN")
    }
    fn is_word_list(&self, key: &str) -> bool {
        key == "months"
    }
}

/// A plugin in `tag` with `texts`, the JSON inside the braces.
pub fn plugin(tag: &str, texts: &str) -> String {
    format!(
        r#"{{"argusPlugin":1,"kind":"language","id":"contoso.{}","version":"1.0.0","name":"Test",
"authors":["Contoso"],"license":"MIT","catalog":"0.9.2",
"language":{{"tag":"{tag}","fallback":"en-US"}},"texts":{{{texts}}}}}"#,
        tag.to_lowercase()
    )
}
