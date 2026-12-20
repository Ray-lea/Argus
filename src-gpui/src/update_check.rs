//! `argus.exe --argus-verify-update <manifest> <folder>`: checks a release's
//! update manifest and the files it names (by the last part of their address,
//! in `folder`) with the keys built into this program, the way an installed
//! copy checks them before installing. The release workflow runs it with the
//! new build and with the builds the update channels offer now
//! (scripts/update-acceptance.mjs), so a release those copies would refuse is
//! never published. Here the post-quantum signature is required whenever the
//! build lists keys, even while the app itself only logs it.
//!
//! Prints a JSON report (`passed`, then `checked` or `error`) and exits with
//! 0 when every artifact passes, 1 when one does not, 87 on wrong arguments.

use crate::update_signature::{Signatures, TrustedKeys, verify_update};
use crate::update_transport::PlatformEntry;
use argus_update_signature::{Arch, Artifact};
use serde_json::{Value, json};
use std::path::Path;

const FLAG: &str = "--argus-verify-update";
/// As much as the updater reads of a manifest.
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;

pub fn run_mode() -> Option<i32> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_none_or(|first| first != FLAG) {
        return None;
    }
    let [_, manifest, folder] = args.as_slice() else {
        return Some(87);
    };
    let keys = TrustedKeys::embedded().strict();
    let (code, report) = match check_release(Path::new(manifest), Path::new(folder), &keys) {
        Ok(checked) => (0, json!({ "passed": true, "checked": checked })),
        Err(error) => (1, json!({ "passed": false, "error": error })),
    };
    println!("{report}");
    Some(code)
}

/// The artifacts that passed, or why an installed copy would refuse the release.
fn check_release(
    manifest: &Path,
    folder: &Path,
    keys: &TrustedKeys,
) -> Result<Vec<String>, String> {
    let size = std::fs::metadata(manifest)
        .map_err(|e| format!("manifest: {e}"))?
        .len();
    if size > MAX_MANIFEST_BYTES {
        return Err("manifest is larger than the updater reads".into());
    }
    let text = std::fs::read(manifest).map_err(|e| format!("manifest: {e}"))?;
    let raw: Value = serde_json::from_slice(&text).map_err(|_| "manifest is not JSON")?;
    check_manifest(
        &raw,
        |name| std::fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}")),
        keys,
    )
}

fn check_manifest(
    raw: &Value,
    read: impl Fn(&str) -> Result<Vec<u8>, String>,
    keys: &TrustedKeys,
) -> Result<Vec<String>, String> {
    let version = raw["version"]
        .as_str()
        .ok_or("manifest has no version")?
        .trim_start_matches('v');
    semver::Version::parse(version).map_err(|_| "manifest version is not SemVer")?;
    let platforms = raw["platforms"]
        .as_object()
        .ok_or("manifest has no platforms")?;
    // The entry this build's updater would take must be there.
    if !crate::platform::update_targets()
        .iter()
        .any(|target| platforms.contains_key(target))
    {
        return Err("no entry for this architecture".into());
    }
    let mut checked = Vec::new();
    for (key, platform) in platforms {
        let arch = Arch::of_platform(key).ok_or_else(|| format!("unknown platform {key}"))?;
        let entry = PlatformEntry::read(platform)
            .map_err(|_| format!("{key}: no signature or no https address"))?;
        let name = entry
            .url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .filter(|name| {
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
            })
            .ok_or_else(|| format!("{key}: no plain file name in its address"))?;
        let artifact = Artifact::Installer(arch);
        if Artifact::of_file_name(name) != Some(artifact) {
            return Err(format!("{key}: {name} is not its installer"));
        }
        let data = read(name)?;
        let signatures = Signatures {
            minisign: &entry.signature,
            pq: entry.pq_signature.as_deref(),
        };
        verify_update(&data, signatures, keys, artifact, version)
            .map_err(|_| format!("{key}: {name} fails its signatures"))?;
        checked.push(key.clone());
    }
    match (raw.get("argus"), crate::updater::signed_notes(raw)) {
        (_, Some(notes)) => {
            crate::updater::open_notes(&notes, keys, version, None)
                .map_err(|e| format!("release notes: {e}"))?;
            checked.push("release notes".into());
        }
        (Some(_), None) => return Err("release notes in an unknown form".into()),
        (None, None) => {}
    }
    // The manifest from 0.9.0 lists the notes by language, each in a file of
    // its own that the updater downloads.
    if let Some(listed) = raw.get("notes") {
        let locales = listed
            .as_array()
            .filter(|locales| !locales.is_empty())
            .ok_or("notes listed in an unknown form")?;
        for locale in locales {
            let locale = locale
                .as_str()
                .filter(|locale| argus_update_signature::is_locale(locale))
                .ok_or("notes listed in an unknown form")?;
            let name = format!("release-notes.{locale}.json");
            let data = read(&name)?;
            if data.len() > crate::updater::MAX_NOTES_FILE_BYTES {
                return Err(format!("{name} is larger than the updater reads"));
            }
            let notes = serde_json::from_slice(&data)
                .ok()
                .and_then(crate::updater::signed_notes_in)
                .ok_or_else(|| format!("{name} is not signed notes"))?;
            crate::updater::open_notes(&notes, keys, version, Some(locale))
                .map_err(|e| format!("{name}: {e}"))?;
            checked.push(format!("release notes ({locale})"));
        }
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::check_manifest;
    use crate::update_signature::tests::{DATA, DATA_SIG, keys, pq_key};
    use argus_update_signature::{Arch, Artifact};
    use serde_json::{Value, json};

    /// A manifest for 1.2.3 whose installers are `DATA` under both names.
    fn manifest(pq: Option<&str>) -> Value {
        let entry = |arch: &str| {
            let mut fields = json!({
                "signature": DATA_SIG,
                "url": format!("https://example.invalid/v1.2.3/Argus_1.2.3_{arch}-setup.exe"),
            });
            if let Some(pq) = pq {
                fields["pqSignature"] = json!(pq);
            }
            fields
        };
        let [platform, nsis] = crate::platform::update_targets();
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        json!({
            "version": "1.2.3",
            "platforms": { platform: entry(arch), nsis: entry(arch) },
        })
    }

    fn read(name: &str) -> Result<Vec<u8>, String> {
        assert!(name.starts_with("Argus_1.2.3_"), "{name}");
        Ok(DATA.to_vec())
    }

    #[test]
    fn releases_pass_with_both_signatures_once_keys_are_listed() {
        let pq = pq_key();
        let signature = pq
            .sign(Artifact::Installer(Arch::current()), "1.2.3", DATA)
            .unwrap();
        let strict = keys(Some(&pq), false).strict();
        let checked = check_manifest(&manifest(Some(&signature)), read, &strict).unwrap();
        assert_eq!(checked.len(), 2);
        assert!(check_manifest(&manifest(None), read, &strict).is_err());
        // A build without post-quantum keys checks the minisign signature only.
        assert!(check_manifest(&manifest(None), read, &keys(None, false).strict()).is_ok());
    }

    #[test]
    fn entries_must_name_their_own_installer() {
        let mut raw = manifest(None);
        let [platform, _] = crate::platform::update_targets();
        raw["platforms"][&platform]["url"] = json!("https://example.invalid/Argus_1.2.3_x64.exe");
        assert!(check_manifest(&raw, read, &keys(None, false)).is_err());
        let mut other = manifest(None);
        other["platforms"]
            .as_object_mut()
            .unwrap()
            .retain(|key, _| key.starts_with("linux"));
        assert!(check_manifest(&other, read, &keys(None, false)).is_err());
        // Notes that do not pass fail the release, too.
        let mut notes = manifest(None);
        notes["argus"] = json!({ "releaseNotes": "{}", "signature": DATA_SIG });
        assert!(check_manifest(&notes, read, &keys(None, false)).is_err());
    }

    /// Each language the manifest lists must have its file, signed, beside
    /// the installers; a list in another form fails the release.
    #[test]
    fn listed_notes_files_must_pass() {
        let reading = |name: &str| -> Result<Vec<u8>, String> {
            if name.starts_with("release-notes.") {
                let envelope = json!({ "releaseNotes": "{}", "signature": DATA_SIG });
                Ok(envelope.to_string().into_bytes())
            } else {
                read(name)
            }
        };
        for listed in [
            json!(["en-US"]),
            json!([]),
            json!(["english"]),
            json!("en-US"),
        ] {
            let mut raw = manifest(None);
            raw["notes"] = listed.clone();
            assert!(
                check_manifest(&raw, reading, &keys(None, false)).is_err(),
                "{listed}"
            );
        }
        let mut missing = manifest(None);
        missing["notes"] = json!(["en-US"]);
        let absent = |name: &str| -> Result<Vec<u8>, String> {
            if name.starts_with("release-notes.") {
                Err(format!("{name}: not found"))
            } else {
                read(name)
            }
        };
        assert!(check_manifest(&missing, absent, &keys(None, false)).is_err());
    }
}
