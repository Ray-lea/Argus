//! The signed release notes the update dialog shows: read from a manifest or
//! from a language's file, checked, and downloaded in the interface's language.

use std::sync::Mutex;
use std::time::Duration;

use super::sources::{ReleaseSource, cause};
use crate::update_signature::{SIGNATURE, Signatures, TrustedKeys, verify_update};
use crate::update_state::ReleaseEntry;
use argus_update_signature::Artifact;
use serde::{Deserialize, Serialize};

/// Bounds on the release notes: as a manifest carries them (the manifest
/// itself stays within 2 MiB) or as a language's file holds them. Copies
/// before 0.9 take 512 KiB at most, which latest.json keeps to.
const MAX_NOTES_BYTES: usize = 4 * 1024 * 1024;
/// A language's file holds the notes as text in JSON, with their signatures.
pub(crate) const MAX_NOTES_FILE_BYTES: usize = 2 * MAX_NOTES_BYTES;
const NOTES_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RELEASES: usize = 50;

/// Release notes as a manifest carries them (`argus` in latest.json) or a
/// language's file holds them (`release-notes.<locale>.json`): the exact
/// text that was signed, and its signatures.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignedNotes {
    pub(super) release_notes: String,
    pub(super) signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pq_signature: Option<String>,
}

#[derive(Deserialize)]
struct NotesPayload {
    version: String,
    /// The language of a language's file, whose entries are in it already;
    /// the notes a manifest carries have none.
    #[serde(default)]
    locale: Option<String>,
    releases: Vec<ReleaseEntry>,
}

/// The notes of a language's file last taken up, so that the daily check of
/// a release still offered does not download them again.
pub(super) struct SplitNotes {
    pub(super) version: String,
    pub(super) locale: String,
    /// The languages the release has files for (the manifest's `notes`), to
    /// download another one when the interface language changes.
    pub(super) listed: Vec<String>,
    pub(super) signed: SignedNotes,
    pub(super) releases: Vec<ReleaseEntry>,
}
pub(super) static SPLIT_NOTES: Mutex<Option<SplitNotes>> = Mutex::new(None);

/// The signed release notes a manifest carries, if any. A post-quantum
/// signature that is not text counts as none, as an installer's does
/// (`PlatformEntry::read`): the keys decide whether the notes may show
/// without one.
pub(crate) fn signed_notes(raw: &serde_json::Value) -> Option<SignedNotes> {
    signed_notes_in(raw.get("argus")?.clone())
}

/// Signed notes as a manifest's `argus` or a language's file holds them.
pub(crate) fn signed_notes_in(mut notes: serde_json::Value) -> Option<SignedNotes> {
    if let Some(fields) = notes.as_object_mut()
        && let Some(kind) = fields.get("pqSignature").and_then(not_text)
    {
        fields.remove("pqSignature");
        // Each check of the same manifest finds it again.
        argus_core::diagnostics::warn(
            "update release notes",
            format_args!("pqSignature is {kind}; taken as none"),
        );
    }
    serde_json::from_value(notes).ok()
}

/// What a JSON value that should be text is instead, for the log; `None`
/// for text and null.
fn not_text(value: &serde_json::Value) -> Option<&'static str> {
    use serde_json::Value;
    match value {
        Value::Bool(_) => Some("a boolean"),
        Value::Number(_) => Some("a number"),
        Value::Array(_) => Some("an array"),
        Value::Object(_) => Some("an object"),
        Value::String(_) | Value::Null => None,
    }
}

/// The changelog entries in signed notes, once they pass the signatures. A
/// language's file must hold that `locale`: the notes a manifest carries hold
/// none, so they cannot stand in for one. The error is for the log only.
pub(crate) fn open_notes(
    notes: &SignedNotes,
    keys: &TrustedKeys,
    version: &str,
    locale: Option<&str>,
) -> Result<Vec<ReleaseEntry>, &'static str> {
    if notes.release_notes.len() > MAX_NOTES_BYTES {
        return Err(SIGNATURE);
    }
    let signatures = Signatures {
        minisign: &notes.signature,
        pq: notes.pq_signature.as_deref(),
    };
    verify_update(
        notes.release_notes.as_bytes(),
        signatures,
        keys,
        Artifact::ReleaseNotes,
        version,
    )?;
    let payload: NotesPayload =
        serde_json::from_str(&notes.release_notes).map_err(|_| "invalid or unsupported data")?;
    if payload.version != version {
        return Err(SIGNATURE);
    }
    if locale.is_some_and(|locale| payload.locale.as_deref() != Some(locale)) {
        return Err("notes in another language");
    }
    let mut releases = payload.releases;
    releases.truncate(MAX_RELEASES);
    Ok(releases)
}

/// What the dialog may show about `version`: the signed entries, once they
/// pass the signature.
pub(super) fn notes_for(
    signed: Option<&SignedNotes>,
    keys: &TrustedKeys,
    version: &str,
) -> Option<Vec<ReleaseEntry>> {
    let signed = signed?;
    match open_notes(signed, keys, version, None) {
        Ok(releases) => Some(releases),
        Err(e) => {
            log::warn!("release notes rejected: {e}");
            None
        }
    }
}

/// The language whose notes to download, of those a manifest lists
/// (`notes`): the interface's, or the one the dialog falls back to
/// (`notes_in` in frontend/welcome.rs).
#[cfg(test)]
fn notes_locale(raw: &serde_json::Value, interface: &str) -> Option<String> {
    pick_locale(&listed_locales(raw)?, interface)
}

/// The languages a manifest lists notes files for (`notes`).
pub(super) fn listed_locales(raw: &serde_json::Value) -> Option<Vec<String>> {
    Some(
        raw.get("notes")?
            .as_array()?
            .iter()
            .filter_map(|locale| locale.as_str())
            .filter(|locale| argus_update_signature::is_locale(locale))
            .map(str::to_owned)
            .collect(),
    )
}

/// Of the languages `listed`, the one to show in the `interface` language.
pub(super) fn pick_locale(listed: &[String], interface: &str) -> Option<String> {
    let fallback = if interface.starts_with("zh-") {
        ["zh-CN", "en-US"]
    } else {
        ["en-US", "zh-CN"]
    };
    std::iter::once(interface)
        .chain(fallback)
        .chain(listed.first().map(String::as_str))
        .find(|locale| listed.iter().any(|l| l == locale))
        .map(str::to_owned)
}

/// The language a language's file says it is in.
pub(super) fn notes_language(signed: &SignedNotes) -> Option<String> {
    serde_json::from_str::<NotesPayload>(&signed.release_notes)
        .ok()?
        .locale
}

/// The notes of release `version` in this interface's language, when its
/// manifest lists them by language (`raw["notes"]`), from the file of that
/// language, asked of `sources` in turn. Notes found for the same version
/// and language before are taken again without a download. A file that
/// fails its signatures fails from every source; the update goes on
/// without notes either way.
pub(super) async fn split_notes(
    raw: &serde_json::Value,
    version: &str,
    sources: &[ReleaseSource],
) -> Option<(SignedNotes, Vec<ReleaseEntry>)> {
    let (signed, releases, _) = split_notes_in(listed_locales(raw)?, version, sources).await?;
    Some((signed, releases))
}

/// `split_notes` for the languages `listed`; also says which one it took.
pub(super) async fn split_notes_in(
    listed: Vec<String>,
    version: &str,
    sources: &[ReleaseSource],
) -> Option<(SignedNotes, Vec<ReleaseEntry>, String)> {
    let locale = pick_locale(&listed, argus_core::i18n::locale().tag())?;
    if let Some(kept) = SPLIT_NOTES.lock().unwrap().as_ref()
        && kept.version == version
        && kept.locale == locale
    {
        return Some((kept.signed.clone(), kept.releases.clone(), locale));
    }
    let keys = TrustedKeys::embedded();
    let name = format!("release-notes.{locale}.json");
    let mut causes = Vec::new();
    for source in sources {
        let Ok(url) = source.release_file(version, &name) else {
            continue;
        };
        let bytes = match crate::update_transport::fetch(
            url,
            NOTES_TIMEOUT,
            MAX_NOTES_FILE_BYTES,
            super::routing::policy(sources),
        )
        .await
        {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(e) => {
                causes.push(cause(&e));
                continue;
            }
        };
        let opened = serde_json::from_slice(&bytes)
            .ok()
            .and_then(signed_notes_in)
            .ok_or("invalid or unsupported data")
            .and_then(|signed| {
                open_notes(&signed, &keys, version, Some(&locale)).map(|r| (signed, r))
            });
        return match opened {
            Ok((signed, releases)) => {
                *SPLIT_NOTES.lock().unwrap() = Some(SplitNotes {
                    version: version.to_owned(),
                    locale: locale.clone(),
                    listed,
                    signed: signed.clone(),
                    releases: releases.clone(),
                });
                Some((signed, releases, locale))
            }
            Err(e) => {
                log::warn!("release notes rejected: {e}");
                None
            }
        };
    }
    log::warn!("release notes download failed: {}", causes.join("; "));
    None
}

/// The release whose notes to download again after the interface language
/// changed: the offered release's notes came from a language's file, and
/// another of its files is now the one to show.
pub(super) fn notes_to_relocalize(
    kept: Option<&SplitNotes>,
    offered: Option<&str>,
    interface: &str,
) -> Option<(String, Vec<String>)> {
    let kept = kept.filter(|k| offered == Some(k.version.as_str()))?;
    let wanted = pick_locale(&kept.listed, interface)?;
    (wanted != kept.locale).then(|| (kept.version.clone(), kept.listed.clone()))
}

/// The rest of what a manifest or a notes file holds.
#[cfg(test)]
pub(crate) fn fuzz_manifest(raw: serde_json::Value) {
    let keys = crate::update_signature::tests::keys(None, false);
    for interface in ["zh-CN", "pt-BR", ""] {
        std::hint::black_box(notes_locale(&raw, interface));
    }
    if let Some(notes) = signed_notes(&raw) {
        let _ = std::hint::black_box(open_notes(&notes, &keys, "1.2.3", Some("zh-CN")));
    }
    // As if it had been signed.
    if let Ok(payload) = serde_json::from_value::<NotesPayload>(raw.clone()) {
        std::hint::black_box(payload.releases.len());
    }
    signed_notes_in(raw);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_signature::tests::{keys, pq_key};
    use crate::updater::INSTALLER;
    use crate::updater::tests::{NOTES, NOTES_SIG, notes};

    /// After a language switch, the offered release's notes are downloaded
    /// again only when they came from a language's file and another of its
    /// files is now the one to show.
    #[test]
    fn a_language_switch_downloads_the_notes_of_the_new_language() {
        let kept = SplitNotes {
            version: "1.2.3".into(),
            locale: "en-US".into(),
            listed: ["zh-CN", "en-US", "de-DE"].map(String::from).to_vec(),
            signed: notes(NOTES, None),
            releases: Vec::new(),
        };
        let ask = |offered, interface| notes_to_relocalize(Some(&kept), offered, interface);
        assert_eq!(
            ask(Some("1.2.3"), "de-DE"),
            Some(("1.2.3".to_owned(), kept.listed.clone()))
        );
        assert!(ask(Some("1.2.3"), "zh-TW").is_some());
        // Already in that language, or in the one it falls back to.
        assert_eq!(ask(Some("1.2.3"), "en-US"), None);
        assert_eq!(ask(Some("1.2.3"), "fr-FR"), None);
        // Another release offered now, none, or notes not from a file.
        assert_eq!(ask(Some("1.2.4"), "de-DE"), None);
        assert_eq!(ask(None, "de-DE"), None);
        assert_eq!(notes_to_relocalize(None, Some("1.2.3"), "de-DE"), None);
    }

    /// The interface's language when the release has its notes, else the
    /// one the dialog falls back to; a manifest without the list has none.
    #[test]
    fn notes_are_downloaded_in_the_interface_language_or_its_fallback() {
        let raw = serde_json::json!({ "notes": ["zh-CN", "zh-TW", "en-US", "de-DE", "x", 1] });
        let pick = |interface| notes_locale(&raw, interface);
        assert_eq!(pick("de-DE").as_deref(), Some("de-DE"));
        assert_eq!(pick("zh-TW").as_deref(), Some("zh-TW"));
        assert_eq!(pick("fr-FR").as_deref(), Some("en-US"));
        let chinese = serde_json::json!({ "notes": ["zh-CN", "en-US"] });
        assert_eq!(notes_locale(&chinese, "zh-TW").as_deref(), Some("zh-CN"));
        let other = serde_json::json!({ "notes": ["ja-JP"] });
        assert_eq!(notes_locale(&other, "fr-FR").as_deref(), Some("ja-JP"));
        for raw in [
            serde_json::json!({}),
            serde_json::json!({ "notes": [] }),
            serde_json::json!({ "notes": "en-US" }),
        ] {
            assert_eq!(notes_locale(&raw, "en-US"), None, "{raw}");
        }
    }

    #[test]
    fn release_notes_show_only_when_signed() {
        let keys = keys(None, false);
        let signed = notes(NOTES, None);
        let releases = open_notes(&signed, &keys, "1.2.3", None).unwrap();
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].version, "1.2.3");
        assert_eq!(releases[1].notes, "- Older");
        assert!(open_notes(&signed, &keys, "1.2.4", None).is_err());

        let altered = notes(&NOTES.replace("A fix", "A fiX"), None);
        assert!(open_notes(&altered, &keys, "1.2.3", None).is_err());
        assert!(notes_for(Some(&signed), &keys, "1.2.3").is_some());
        assert!(notes_for(Some(&altered), &keys, "1.2.3").is_none());
        assert!(notes_for(None, &keys, "1.2.3").is_none());
        // The notes a manifest carries name no language: they cannot pass
        // for a language's file.
        assert!(open_notes(&signed, &keys, "1.2.3", Some("en-US")).is_err());

        let manifest = serde_json::json!({
            "version": "1.2.3",
            "argus": { "releaseNotes": NOTES, "signature": NOTES_SIG },
        });
        let found = signed_notes(&manifest).unwrap();
        assert_eq!(found.release_notes, NOTES);
        assert_eq!(found.pq_signature, None);
        assert!(signed_notes(&serde_json::json!({ "version": "1.2.3" })).is_none());
    }

    #[test]
    fn release_notes_carry_their_post_quantum_signature() {
        let pq = pq_key();
        let required = keys(Some(&pq), true);
        let signature = pq
            .sign(Artifact::ReleaseNotes, "1.2.3", NOTES.as_bytes())
            .unwrap();
        let manifest = serde_json::json!({
            "version": "1.2.3",
            "argus": { "releaseNotes": NOTES, "signature": NOTES_SIG, "pqSignature": signature },
        });
        let found = signed_notes(&manifest).unwrap();
        assert!(open_notes(&found, &required, "1.2.3", None).is_ok());
        // An installer's signature does not vouch for the notes.
        let installer = pq.sign(INSTALLER, "1.2.3", NOTES.as_bytes()).unwrap();
        assert!(open_notes(&notes(NOTES, Some(installer)), &required, "1.2.3", None).is_err());
        assert!(open_notes(&notes(NOTES, None), &required, "1.2.3", None).is_err());
        // Until they are required, notes without one still show.
        assert!(open_notes(&notes(NOTES, None), &keys(Some(&pq), false), "1.2.3", None).is_ok());
    }

    /// A post-quantum signature that is not text counts as none, as an
    /// installer's does: the notes still show while such signatures are
    /// optional, and not once they are required. The notes and their
    /// minisign signature must still be text.
    #[test]
    fn a_malformed_optional_post_quantum_signature_leaves_the_notes() {
        use serde_json::json;
        let pq = pq_key();
        for wrong in [json!(true), json!(1), json!(["x"]), json!({}), json!(null)] {
            let manifest = json!({
                "version": "1.2.3",
                "argus": { "releaseNotes": NOTES, "signature": NOTES_SIG, "pqSignature": wrong },
            });
            let found = signed_notes(&manifest);
            assert!(
                found
                    .as_ref()
                    .is_some_and(|notes| notes.pq_signature.is_none()),
                "{wrong}"
            );
            assert!(notes_for(found.as_ref(), &keys(Some(&pq), false), "1.2.3").is_some());
            assert!(notes_for(found.as_ref(), &keys(Some(&pq), true), "1.2.3").is_none());
        }
        for argus in [
            json!({ "releaseNotes": 1, "signature": NOTES_SIG }),
            json!({ "releaseNotes": NOTES, "signature": true }),
            json!({ "releaseNotes": NOTES }),
            json!("notes"),
        ] {
            let manifest = json!({ "version": "1.2.3", "argus": argus });
            assert!(signed_notes(&manifest).is_none(), "{argus}");
        }
    }

    #[test]
    fn release_notes_carry_their_translations() {
        let payload: NotesPayload = serde_json::from_str(
            r#"{"version":"1.2.3","releases":[
                {"version":"1.2.3","date":"2026-10-21","notes":"- 修复","translations":{"en-US":"- A fix"}},
                {"version":"1.2.2","date":"2026-10-12","notes":"- 旧版"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(payload.releases[0].translations["en-US"], "- A fix");
        // Notes signed before translations existed still read.
        assert!(payload.releases[1].translations.is_empty());
        // The interface gets them; an entry without any has no field for them.
        let sent = serde_json::to_value(&payload.releases).unwrap();
        assert_eq!(sent[0]["translations"]["en-US"], "- A fix");
        assert!(sent[1].get("translations").is_none());
    }
}
