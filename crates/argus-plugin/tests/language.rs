//! Whole plugin files: what is refused, what is left out and what is used.
mod common;
use argus_plugin::{
    Coverage, Field, Header, MAX_BYTES, MAX_TEXTS, Note, PluginError, Reason, inspect, is_id,
    load_language, sync, template,
};
use common::{HOST, plugin};

fn error(json: &str) -> PluginError {
    let error = load_language(json.as_bytes(), &HOST).unwrap_err();
    // Whatever a list shows of a file, using it says the same.
    if !matches!(
        error,
        PluginError::TooManyTexts | PluginError::DuplicateKey | PluginError::Field(Field::Fallback)
    ) && !matches!(error, PluginError::Malformed { .. })
    {
        assert_eq!(inspect(json.as_bytes()).unwrap_err(), error);
    }
    error
}

#[test]
fn a_plugin_is_used_text_by_text() {
    let json = plugin(
        "nl-NL",
        r#""page.processes":["Processen","4a81a7ba"],
           "page.end":["{name} beëindigen?","00000000","End {name}?"],
           "page.rich":["Argus is gratis",""],
           "rows.one":["{count} rij","13b67d9a"],"rows.other":["{count} rijen","13b67d9a"],
           "months":["jan. feb.",""],
           "group.other":["  ",""],
           "danger.confirm":["Toch uitvoeren",""],
           "page.gone":["Weg",""]"#,
    );
    let (language, report) = load_language(json.as_bytes(), &HOST).unwrap();
    assert_eq!(language.manifest.id, "contoso.nl-nl");
    assert_eq!(language.manifest.tag.as_str(), "nl-NL");
    assert_eq!(language.texts["page.end"], "{name} beëindigen?");
    assert_eq!(language.texts["rows.one"], "{count} rij");
    let mut keys: Vec<_> = language.texts.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "danger.confirm",
            "months",
            "page.end",
            "page.processes",
            "rows.one",
            "rows.other"
        ]
    );
    assert_eq!(report.refused, [("page.rich".to_owned(), Reason::Markup)]);
    // Shown all the same.
    assert_eq!(report.noted, [("months".to_owned(), Note::WordCount)]);
    assert_eq!((report.used, report.empty, report.unknown), (6, 1, 1));
    assert_eq!(report.stale, ["page.end"]);
    assert_eq!(report.missing, ["bytes", "group.other", "page.rich"]);
    assert_eq!(
        report.coverage,
        Coverage {
            translated: 5,
            total: 8
        }
    );
    assert_eq!(report.coverage.percent(), 62);
}

#[test]
fn plural_messages_need_the_forms_of_their_language() {
    // One text for every number, as in a language without plural forms.
    let one_text = plugin("vi-VN", r#""rows":["{count} dòng",""]"#);
    let (language, report) = load_language(one_text.as_bytes(), &HOST).unwrap();
    assert_eq!(language.texts["rows"], "{count} dòng");
    assert!(!report.missing.contains(&"rows".to_owned()));
    // Polish has four.
    let polish = plugin(
        "pl-PL",
        r#""rows.one":["{count} wiersz",""],"rows.other":["{count} wiersza",""]"#,
    );
    let (language, report) = load_language(polish.as_bytes(), &HOST).unwrap();
    assert_eq!(language.plural.form("5"), "many");
    assert_eq!(report.used, 2);
    assert!(report.missing.contains(&"rows".to_owned()));
}

#[test]
fn a_file_that_is_not_a_plugin_is_refused_whole() {
    let good = plugin("nl-NL", "");
    assert!(load_language(good.as_bytes(), &HOST).is_ok());
    let malformed = |json: &str| {
        assert!(
            matches!(error(json), PluginError::Malformed { .. }),
            "{json}"
        );
    };
    malformed("");
    malformed("[]");
    malformed("{}");
    malformed(&good[..good.len() - 1]);
    malformed(&format!("{good}x"));
    malformed(&good.replacen('{', r#"{"run":"calc.exe","#, 1));
    malformed(&good.replace(r#""tag""#, r#""font":"x.ttf","tag""#));
    malformed(&good.replacen(r#""kind""#, r#""id":"contoso.other","kind""#, 1));
    malformed(&good.replace(r#""argusPlugin":1"#, r#""argusPlugin":-1"#));
    malformed(&good.replace(r#""argusPlugin":1"#, r#""argusPlugin":1e999"#));
    malformed(&good.replace(
        r#""version":"1.0.0""#,
        r#""version":100000000000000000000000"#,
    ));
    for texts in [
        r#""page.end":"text""#,
        r#""page.end":["text"]"#,
        r#""page.end":["text","",""," "]"#,
        r#""page.end":["text",1]"#,
        r#""page.end":["text","",null]"#,
        r#""page.end":{"one":"x"}"#,
        r#""page.end":["\ud800",""]"#,
    ] {
        malformed(&plugin("nl-NL", texts));
    }
    malformed(&format!("{}{}", "[".repeat(200_000), "]".repeat(200_000)));
    malformed(&plugin(
        "nl-NL",
        &format!(r#""a":{}1{}"#, "[".repeat(5000), "]".repeat(5000)),
    ));
    assert_eq!(
        error(&format!("\u{feff}{good}")),
        PluginError::ByteOrderMark
    );
    let mut bytes = good.clone().into_bytes();
    let at = good.find("Contoso").unwrap();
    bytes[at] = 0xff;
    assert_eq!(
        load_language(&bytes, &HOST).unwrap_err(),
        PluginError::NotUtf8
    );
}

#[test]
fn a_newer_format_or_another_kind_says_so() {
    let good = plugin("nl-NL", "");
    let newer = good.replace(r#""argusPlugin":1"#, r#""argusPlugin":2"#);
    assert_eq!(error(&newer), PluginError::UnknownFormat);
    // With fields this version does not know, too.
    assert_eq!(
        error(&newer.replacen('{', r#"{"signature":"x","#, 1)),
        PluginError::UnknownFormat
    );
    let theme = good.replace(r#""kind":"language""#, r#""kind":"theme""#);
    assert_eq!(error(&theme), PluginError::UnknownKind);
    assert_eq!(
        error(&theme.replacen('{', r#"{"colors":{},"#, 1)),
        PluginError::UnknownKind
    );
}

#[test]
fn limits_hold_at_their_edges() {
    let fill = |length: usize| {
        let empty = plugin("nl-NL", r#""x":["",""]"#);
        let mut json = plugin(
            "nl-NL",
            &format!(r#""x":["{}",""]"#, "y".repeat(length - empty.len())),
        );
        assert_eq!(json.len(), length);
        json.shrink_to_fit();
        json
    };
    assert!(load_language(fill(MAX_BYTES).as_bytes(), &HOST).is_ok());
    assert_eq!(error(&fill(MAX_BYTES + 1)), PluginError::TooLarge);
    let keys = |count: usize| {
        let texts: Vec<_> = (0..count).map(|n| format!(r#""k{n}":["",""]"#)).collect();
        plugin("nl-NL", &texts.join(","))
    };
    let (_, report) = load_language(keys(MAX_TEXTS).as_bytes(), &HOST).unwrap();
    assert_eq!(report.unknown, MAX_TEXTS);
    assert_eq!(error(&keys(MAX_TEXTS + 1)), PluginError::TooManyTexts);
    assert_eq!(
        error(&plugin(
            "nl-NL",
            r#""months":["a b c",""],"months":["d e f",""]"#
        )),
        PluginError::DuplicateKey
    );
    // The same key, spelled with an escape.
    assert_eq!(
        error(&plugin(
            "nl-NL",
            r#""months":["a b c",""],"m\u006fnths":["d e f",""]"#
        )),
        PluginError::DuplicateKey
    );
}

#[test]
fn manifest_fields_follow_their_rules() {
    let good = plugin("nl-NL", "");
    let with = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        error(&good.replacen(from, to, 1))
    };
    for id in [
        "contoso",
        "Contoso.nl",
        "a.b.c.d.e",
        ".nl",
        "a..b",
        "-a.b",
        "a-.b",
        "..\\\\..",
        "a.b/c",
        "a.con:x",
    ] {
        assert_eq!(
            with("contoso.nl-nl", id),
            PluginError::Field(Field::Id),
            "{id}"
        );
    }
    assert!(is_id("contoso.nl-nl") && is_id("a.b.c.4"));
    assert!(!is_id(&format!("a.{}", "x".repeat(33))));
    for version in [
        "1.0",
        "1.0.0.0",
        "01.0.0",
        "1.0.0-",
        "v1.0.0",
        "1.0.0-a..b",
        "1.0.0 ",
    ] {
        assert_eq!(
            with("1.0.0", version),
            PluginError::Field(Field::Version),
            "{version}"
        );
    }
    assert!(load_language(good.replace("1.0.0", "1.0.0-beta.1+5").as_bytes(), &HOST).is_ok());
    assert!(
        load_language(
            good.replace("Contoso\"", "https://contoso.example\"")
                .as_bytes(),
            &HOST
        )
        .is_ok()
    );
    for name in ["", "  ", "a\\nb", "a\\u202eb"] {
        assert_eq!(
            with("\"Test\"", &format!("\"{name}\"")),
            PluginError::Field(Field::Name),
            "{name}"
        );
    }
    assert_eq!(
        with("\"Test\"", &format!("\"{}\"", "é".repeat(65))),
        PluginError::Field(Field::Name)
    );
    assert_eq!(
        with("[\"Contoso\"]", "[]"),
        PluginError::Field(Field::Authors)
    );
    assert_eq!(
        with("[\"Contoso\"]", "[\"a\",\"\"]"),
        PluginError::Field(Field::Authors)
    );
    assert_eq!(
        with("\"MIT\"", "\"\\u0007\""),
        PluginError::Field(Field::License)
    );
    assert_eq!(with("0.9.2", "latest"), PluginError::Field(Field::Catalog));
    assert_eq!(
        with("\"nl-NL\"", "\"nl_NL\""),
        PluginError::Field(Field::Tag)
    );
    assert_eq!(
        with("\"en-US\"", "\"en us\""),
        PluginError::Field(Field::Fallback)
    );
    // A language, but none the host has.
    assert_eq!(
        with("\"en-US\"", "\"it-IT\""),
        PluginError::Field(Field::Fallback)
    );
}

#[test]
fn templates_are_plugins_and_grow_into_translations() {
    let header = Header {
        id: "contoso.pl",
        name: "Polski",
        author: "Contoso",
        catalog: "0.9.2",
        tag: "pl-PL",
        fallback: "en-US",
    };
    let empty = template(&HOST, &header);
    let (language, report) = load_language(empty.as_bytes(), &HOST).unwrap();
    assert_eq!(language.manifest.name, "Polski");
    assert_eq!(
        report.coverage,
        Coverage {
            translated: 0,
            total: 8
        }
    );
    assert!(
        empty.contains(r#""rows.many": ["", "13b67d9a", "{count} rows"]"#),
        "{empty}"
    );
    assert!(empty.contains(r#""rows.one": ["", "13b67d9a", "{count} row"]"#));
    assert!(empty.contains(r#""danger.confirm": ["", "#));
    // Nothing to bring up to date.
    assert_eq!(sync(empty.as_bytes(), &HOST, "0.9.2", false).unwrap(), {
        empty.clone()
    });
    let edited = empty
        .replace(
            r#""page.processes": ["", "4a81a7ba""#,
            r#""page.processes": ["Procesy", "00000000""#,
        )
        .replace(
            r#""months": ["", "#,
            r#""page.gone": ["x", "", ""], "months": ["", "#,
        );
    let kept = sync(edited.as_bytes(), &HOST, "0.9.3", false).unwrap();
    assert!(kept.contains(r#""page.processes": ["Procesy", "00000000", "Processes"]"#));
    assert!(kept.contains(r#""catalog": "0.9.3""#));
    assert!(!kept.contains("page.gone"));
    assert_eq!(
        load_language(kept.as_bytes(), &HOST).unwrap().1.stale,
        ["page.processes"]
    );
    let accepted = sync(edited.as_bytes(), &HOST, "0.9.3", true).unwrap();
    assert!(accepted.contains(r#""page.processes": ["Procesy", "4a81a7ba", "Processes"]"#));
}

#[test]
fn a_number_english_says_one_way_may_have_plural_forms() {
    let file = plugin(
        "es-ES",
        r#""bytes.one":["{count} byte",""],"bytes.many":["{count} de bytes",""],"bytes.other":["{count} bytes",""],
           "page.processes.one":["Proceso",""]"#,
    );
    let (language, report) = load_language(file.as_bytes(), &HOST).unwrap();
    assert_eq!(language.texts.len(), 3);
    assert!(!report.missing.contains(&"bytes".to_owned()));
    // A text without a number has no forms.
    assert_eq!(report.unknown, 1);
}
