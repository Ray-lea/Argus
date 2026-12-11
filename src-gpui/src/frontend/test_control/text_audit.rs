//! `inspectText`: the text of one complete frame in each shown window that
//! does not fit where it is drawn (`gpui::Window::request_text_audit`), so
//! that a step file finds it without looking at a capture
//! (docs/development/gpui/test-controls.md#检查与诊断).
//!
//! The windows record a frame, and the findings are printed as `ui-text`:
//! text that spills out of its box (`overflow`), is cut off by a box that
//! does not scroll or by the window's edge (`clipped`), or is shortened with
//! an ellipsis (`truncated`). A finding names the catalog key when its text
//! is the interface's own, so that a script can tell a cut-short label from
//! a cut-short process name.
use super::*;
use gpui_kit::gpui::AuditedText;
use std::collections::HashMap;

/// How long the windows have to draw the frame they record.
const WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

impl Desktop {
    /// Asks each shown window for a recorded frame and prints `ui-text` with
    /// what they found once they have all drawn it, or after `WITHIN`.
    pub(super) fn inspect_text(
        &mut self,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let main = window.window_handle();
        window.request_text_audit();
        let mut asked = vec![main];
        for other in cx.windows() {
            if other != main
                && other
                    .update(cx, |_, window, _| {
                        let shown = window.is_visible();
                        if shown {
                            window.request_text_audit();
                        }
                        shown
                    })
                    .unwrap_or(false)
            {
                asked.push(other);
            }
        }
        let started = Instant::now();
        cx.spawn_in(window, async move |this, cx| {
            let mut found: Vec<Value> = Vec::new();
            let mut waiting = asked;
            loop {
                smol::Timer::after(std::time::Duration::from_millis(16)).await;
                let Ok(()) = this.update_in(cx, |_, window, cx| {
                    let catalog = Catalog::current();
                    waiting.retain(|&handle| {
                        let report = |window: &mut Window| {
                            let texts = window.take_text_audit()?;
                            Some(window_report(handle == main, window, &texts, &catalog))
                        };
                        let report = if handle == main {
                            report(window)
                        } else {
                            handle
                                .update(cx, |_, window, _| report(window))
                                .ok()
                                .flatten()
                        };
                        match report {
                            Some(report) => {
                                found.push(report);
                                false
                            }
                            None => true,
                        }
                    });
                }) else {
                    return;
                };
                if waiting.is_empty() || started.elapsed() >= WITHIN {
                    println!(
                        "{}",
                        json!({"event":"ui-text","label":label,"windows":found,
                            "missing":waiting.len()})
                    );
                    return;
                }
            }
        })
        .detach();
    }
}

/// One window's part of `ui-text`.
fn window_report(main: bool, window: &Window, texts: &[AuditedText], catalog: &Catalog) -> Value {
    let scale = window.scale_factor();
    let viewport = window.viewport_size();
    let findings: Vec<Value> = texts
        .iter()
        .flat_map(|text| findings(text, scale, catalog))
        .collect();
    json!({
        "main": main,
        "title": crate::shell::window_title(window),
        "scale": scale,
        "size": [f32::from(viewport.width), f32::from(viewport.height)],
        "texts": texts.len(),
        "findings": findings,
    })
}

/// What is wrong with one text, if anything: it spills out of its box
/// (`overflow`), or else the mask it is painted in cuts it (`clipped`); and,
/// either way, truncation shortened it (`truncated`).
fn findings(text: &AuditedText, scale: f32, catalog: &Catalog) -> Vec<Value> {
    let slack = 1. / scale;
    let (ink, bounds) = (rect(text.ink), rect(text.bounds));
    let beyond = [
        ("left", bounds[0] - ink[0]),
        ("right", (ink[0] + ink[2]) - (bounds[0] + bounds[2])),
        ("top", bounds[1] - ink[1]),
        ("bottom", (ink[1] + ink[3]) - (bounds[1] + bounds[3])),
    ];
    let spills: Vec<&str> = beyond
        .iter()
        .filter(|(_, by)| *by > slack)
        .map(|(side, _)| *side)
        .collect();
    let cut: Vec<&str> = [
        ("left", text.cut.left),
        ("right", text.cut.right),
        ("top", text.cut.top),
        ("bottom", text.cut.bottom),
    ]
    .iter()
    .filter(|(_, cut)| *cut)
    .map(|(side, _)| *side)
    .collect();
    let key = catalog.key_of(&text.text);
    let finding = |kind: &str, edges: &[&str]| {
        json!({
            "kind": kind,
            "text": text.text.as_ref(),
            "shown": text.shown.as_ref().map(|shown| shown.as_ref()),
            "key": key.map(|(key, _)| key),
            "filled": key.is_some_and(|(_, filled)| filled),
            "role": text.role,
            "bounds": bounds.map(round),
            "ink": ink.map(round),
            "clip": (kind == "clipped").then(|| rect(text.mask).map(round)),
            "edges": edges,
        })
    };
    let mut found = Vec::new();
    if !spills.is_empty() {
        found.push(finding("overflow", &spills));
    } else if !cut.is_empty() {
        found.push(finding("clipped", &cut));
    }
    if text.shown.is_some() {
        found.push(finding("truncated", &[]));
    }
    found
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

fn round(value: f32) -> f32 {
    (value * 100.).round() / 100.
}

/// The current language's catalog, to tell the interface's own text from
/// data: a text either is a catalog text, or fills in a template's
/// placeholders.
struct Catalog {
    texts: HashMap<String, &'static str>,
    templates: Vec<Template>,
}

struct Template {
    key: &'static str,
    /// The literal text around the placeholders, in order.
    pieces: Vec<String>,
    /// How many letters the literal text has: the template with the most
    /// wins.
    literal: usize,
}

impl Catalog {
    fn current() -> Self {
        Self::from_texts(argus_core::i18n::texts(argus_core::i18n::locale()))
    }

    fn from_texts(texts: impl Iterator<Item = (&'static str, &'static str)>) -> Self {
        let mut catalog = Catalog {
            texts: HashMap::new(),
            templates: Vec::new(),
        };
        let mut entries: Vec<_> = texts.collect();
        // The same text under several keys names the first in order.
        entries.sort_unstable();
        let keys: std::collections::HashSet<&str> = entries.iter().map(|(key, _)| *key).collect();
        for (key, text) in entries {
            let key = plural_base(key, &keys);
            let pieces = pieces(&without_tags(text));
            if pieces.len() == 1 {
                catalog.texts.entry(pieces[0].clone()).or_insert(key);
                continue;
            }
            let literal = pieces
                .iter()
                .flat_map(|piece| piece.chars())
                .filter(|c| c.is_alphabetic())
                .count();
            // A template of placeholders and punctuation (`"{path}"`,
            // `{a} · {b}`) fits any text.
            if literal >= 2 {
                catalog.templates.push(Template {
                    key,
                    pieces,
                    literal,
                });
            }
        }
        catalog
            .templates
            .sort_by(|a, b| b.literal.cmp(&a.literal).then(a.key.cmp(b.key)));
        catalog
    }

    /// The key of the catalog text `text` is, or of the template it fills in
    /// (with `true`: then it holds data too, which can be any length).
    fn key_of(&self, text: &str) -> Option<(&'static str, bool)> {
        if let Some(key) = self.texts.get(text) {
            return Some((key, false));
        }
        self.templates
            .iter()
            .find(|template| fills(&template.pieces, text))
            .map(|template| (template.key, true))
    }
}

/// `key` without the plural form it ends in (`.one`, `.other`), when it is
/// one form of a message with several.
fn plural_base(key: &'static str, keys: &std::collections::HashSet<&str>) -> &'static str {
    const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
    let Some((base, form)) = key.rsplit_once('.') else {
        return key;
    };
    let forms = FORMS
        .iter()
        .filter(|form| keys.contains(format!("{base}.{form}").as_str()))
        .count();
    if FORMS.contains(&form) && forms >= 2 {
        base
    } else {
        key
    }
}

/// The literal text of a template around its `{placeholders}`, in order: one
/// piece for a text without placeholders.
fn pieces(template: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let name = &rest[open + 1..open + close];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            // Not a placeholder: the braces are text.
            pieces.last_mut().unwrap().push_str(&rest[..open + 1]);
            rest = &rest[open + 1..];
            continue;
        }
        pieces.last_mut().unwrap().push_str(&rest[..open]);
        pieces.push(String::new());
        rest = &rest[open + close + 1..];
    }
    pieces.last_mut().unwrap().push_str(rest);
    pieces
}

/// The text a rich text template shows: its markup tags (`<link>`, `</u>`)
/// left out.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let tag = rest[open + 1..]
            .find('>')
            .map(|close| &rest[open + 1..open + 1 + close]);
        match tag {
            Some(tag)
                if !tag.is_empty()
                    && tag
                        .trim_start_matches('/')
                        .chars()
                        .all(|c| c.is_ascii_alphabetic()) =>
            {
                out.push_str(&rest[..open]);
                rest = &rest[open + tag.len() + 2..];
            }
            _ => {
                out.push_str(&rest[..open + 1]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether `text` fills in a template whose literal pieces are `pieces`.
fn fills(pieces: &[String], text: &str) -> bool {
    let (Some((first, rest)), true) = (pieces.split_first(), pieces.len() >= 2) else {
        return false;
    };
    let Some(after_first) = text.strip_prefix(first.as_str()) else {
        return false;
    };
    let (last, middle) = rest.split_last().expect("two pieces at least");
    let Some(mut between) = after_first.strip_suffix(last.as_str()) else {
        return false;
    };
    for piece in middle {
        match between.find(piece.as_str()) {
            Some(at) => between = &between[at + piece.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{Catalog, fills, pieces, without_tags};

    fn catalog(entries: &[(&'static str, &'static str)]) -> Catalog {
        Catalog::from_texts(entries.iter().copied())
    }

    #[test]
    fn splits_templates_around_placeholders() {
        assert_eq!(pieces("a {x} b {y}"), ["a ", " b ", ""]);
        assert_eq!(pieces("plain"), ["plain"]);
        assert_eq!(pieces("{not a name} {n}"), ["{not a name} ", ""]);
    }

    #[test]
    fn leaves_markup_tags_out() {
        assert_eq!(without_tags("see <link>docs</link> now"), "see docs now");
        assert_eq!(without_tags("a < b > c"), "a < b > c");
    }

    #[test]
    fn matches_filled_templates() {
        let template = pieces("Update to {version}…");
        assert!(fills(&template, "Update to 0.9.0…"));
        assert!(!fills(&template, "Update to 0.9.0"));
        let template = pieces("{a} of {b} done");
        assert!(fills(&template, "3 of 7 done"));
        assert!(!fills(&template, "3 or 7 done"));
    }

    #[test]
    fn names_the_key_of_interface_text() {
        let catalog = catalog(&[
            ("tray.quit", "Quit"),
            ("tray.update", "Update to {version}…"),
            ("rows.one", "{count} row"),
            ("rows.other", "{count} rows"),
            ("bare", "{name}"),
            ("quoted", "\"{path}\""),
        ]);
        assert_eq!(catalog.key_of("Quit"), Some(("tray.quit", false)));
        // A filled template holds data too.
        assert_eq!(
            catalog.key_of("Update to 1.2…"),
            Some(("tray.update", true))
        );
        // Plural forms name the message.
        assert_eq!(catalog.key_of("5 rows"), Some(("rows", true)));
        // A template of placeholders and punctuation does not claim data.
        assert_eq!(catalog.key_of("explorer.exe"), None);
        assert_eq!(catalog.key_of("\"C:\\Tools\\tool.exe\""), None);
    }
}
