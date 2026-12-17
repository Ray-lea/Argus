use argus_update_signature::{Arch, Artifact, Error, PublicKey, SecretKey, statement, verify};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixture.json")).unwrap()
}

fn text(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap().to_owned()
}

const DATA: &[u8] = b"argus signed installer";

fn pair() -> (SecretKey, Vec<PublicKey>) {
    let secret = SecretKey::from_seed([7; 32]);
    let public = PublicKey::decode(&secret.public_key()).unwrap();
    (secret, vec![public])
}

#[test]
fn a_signature_covers_the_bytes_the_artifact_and_the_version() {
    let (secret, keys) = pair();
    let x64 = Artifact::Installer(Arch::X64);
    let signature = secret.sign(x64, "1.2.3", DATA).unwrap();
    assert_eq!(
        verify(&keys, x64, "1.2.3", DATA, &signature),
        Ok(secret.id())
    );
    // A leading `v` names the same version, as in the minisign check.
    assert!(verify(&keys, x64, "v1.2.3", DATA, &signature).is_ok());
    for (artifact, version, data) in [
        (x64, "1.2.3", &b"argus signed installeR"[..]),
        (x64, "1.2.4", DATA),
        (Artifact::Installer(Arch::Arm64), "1.2.3", DATA),
        (Artifact::ReleaseNotes, "1.2.3", DATA),
    ] {
        assert_eq!(
            verify(&keys, artifact, version, data, &signature),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn only_trusted_keys_and_wellformed_signatures_pass() {
    let (secret, keys) = pair();
    let other = SecretKey::from_seed([8; 32]);
    let x64 = Artifact::Installer(Arch::X64);
    let foreign = other.sign(x64, "1.2.3", DATA).unwrap();
    assert_eq!(
        verify(&keys, x64, "1.2.3", DATA, &foreign),
        Err(Error::UnknownKey)
    );
    // Either of several trusted keys (the primary and the offline backup).
    let both = vec![
        PublicKey::decode(&other.public_key()).unwrap(),
        PublicKey::decode(&secret.public_key()).unwrap(),
    ];
    assert_eq!(verify(&both, x64, "1.2.3", DATA, &foreign), Ok(other.id()));
    assert_eq!(
        verify(&[], x64, "1.2.3", DATA, &foreign),
        Err(Error::UnknownKey)
    );

    // Another key's signature under this key's id does not pass either.
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut forged = STANDARD.decode(&foreign).unwrap();
    let own = STANDARD
        .decode(secret.sign(x64, "1.2.3", DATA).unwrap())
        .unwrap();
    forged[..8].copy_from_slice(&own[..8]);
    assert_eq!(
        verify(&keys, x64, "1.2.3", DATA, &STANDARD.encode(&forged)),
        Err(Error::Invalid)
    );
    let truncated = STANDARD.encode(&own[..own.len() - 1]);
    for bad in ["", "not base64", truncated.as_str()] {
        assert_eq!(
            verify(&keys, x64, "1.2.3", DATA, bad),
            Err(Error::Malformed)
        );
    }
}

#[test]
fn versions_stay_plain_text() {
    let x64 = Artifact::Installer(Arch::X64);
    for version in ["", "v", "1.2.3\nartifact:release-notes", "1.2.3 ", "1/2"] {
        assert_eq!(statement(x64, version, DATA), Err(Error::InvalidVersion));
    }
    let long = "1".repeat(65);
    assert_eq!(statement(x64, &long, DATA), Err(Error::InvalidVersion));
    assert!(statement(x64, "1.2.3-beta.1+build.5", DATA).is_ok());
}

#[test]
fn artifacts_follow_the_release_file_names_and_manifest_keys() {
    assert_eq!(
        Artifact::of_file_name("Argus_0.8.0-beta.1_x64-setup.exe"),
        Some(Artifact::Installer(Arch::X64))
    );
    assert_eq!(
        Artifact::of_file_name("Argus_0.8.0_arm64-setup.exe"),
        Some(Artifact::Installer(Arch::Arm64))
    );
    assert_eq!(
        Artifact::of_file_name("release-notes.json"),
        Some(Artifact::ReleaseNotes)
    );
    for name in ["release-notes.de-DE.json", "release-notes.zh-TW.json"] {
        assert_eq!(Artifact::of_file_name(name), Some(Artifact::ReleaseNotes));
    }
    for name in [
        "release-notes.de.json",
        "release-notes.DE-de.json",
        "release-notes..json",
        "release-notes.de-DE.json.sig",
    ] {
        assert_eq!(Artifact::of_file_name(name), None, "{name}");
    }
    assert_eq!(Artifact::of_file_name("Argus_0.8.0_x64.exe"), None);
    for (key, arch) in [
        ("windows-x86_64", Some(Arch::X64)),
        ("windows-x86_64-nsis", Some(Arch::X64)),
        ("windows-aarch64", Some(Arch::Arm64)),
        ("windows-aarch64-nsis", Some(Arch::Arm64)),
        ("linux-x86_64", None),
        ("windows-i686", None),
    ] {
        assert_eq!(Arch::of_platform(key), arch, "{key}");
    }
}

#[test]
fn secret_keys_round_trip_as_text() {
    let (secret, _) = pair();
    let again = SecretKey::decode(&secret.encode()).unwrap();
    assert_eq!(again.public_key(), secret.public_key());
    assert_eq!(again.id(), secret.id());
    // The minisign secret key or a bare seed is not taken for one.
    assert!(SecretKey::decode("dW50cnVzdGVkIGNvbW1lbnQ6").is_none());
    assert!(SecretKey::decode("argus-ml-dsa-65-seed:AAEC").is_none());
    assert!(PublicKey::decode("AAEC").is_none());
}

/// The test key in fixture.json, also used by scripts/tests: the same seed
/// must give the same key and, signing deterministically, the same signature
/// with any version of the ML-DSA code; and OpenSSL's signature must pass.
#[test]
fn signatures_match_openssl_and_stay_stable() {
    let fixture = fixture();
    let secret = SecretKey::decode(&text(&fixture, "secretKey")).unwrap();
    assert_eq!(secret.public_key(), text(&fixture, "publicKey"));
    assert_eq!(secret.id().to_string(), text(&fixture, "keyId"));
    let artifact = Artifact::Installer(Arch::X64);
    assert_eq!(artifact.label(), text(&fixture, "artifact"));
    let version = text(&fixture, "version");
    let data = text(&fixture, "data");
    let keys = [PublicKey::decode(&text(&fixture, "publicKey")).unwrap()];
    let ours = secret.sign(artifact, &version, data.as_bytes()).unwrap();
    assert_eq!(ours, text(&fixture, "signature"));
    for signature in [ours, text(&fixture, "opensslSignature")] {
        assert_eq!(
            verify(&keys, artifact, &version, data.as_bytes(), &signature),
            Ok(secret.id())
        );
    }
}

/// The updater checks signatures on its own thread; verification must not
/// need much of its stack, even unoptimized.
#[test]
fn verification_fits_a_small_stack() {
    let (secret, keys) = pair();
    let x64 = Artifact::Installer(Arch::X64);
    let signature = secret.sign(x64, "1.2.3", DATA).unwrap();
    let checked = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || verify(&keys, x64, "1.2.3", DATA, &signature).is_ok())
        .unwrap()
        .join()
        .unwrap();
    assert!(checked);
}
