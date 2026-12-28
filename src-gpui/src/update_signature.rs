//! The signatures an update must carry, checked against the keys this build
//! trusts (`updater` in resources/app.json).
//!
//! Every installer and the release notes carry a minisign (Ed25519) signature
//! whose trusted comment names the version. A build that lists post-quantum
//! keys (`pqPubkeys`) also checks the ML-DSA-65 signature beside it
//! (crates/argus-update-signature). With `pqRequired` both must pass; without
//! it a missing or failing post-quantum signature is only logged, so the first
//! release that checks them cannot keep its users from the next update.

use argus_update_signature::{Artifact, PublicKey};
use serde_json::Value;

/// What the diagnostic log records for a failed signature check.
pub(crate) const SIGNATURE: &str = "signature or certificate validation failed";

/// The keys a build trusts.
#[derive(Clone, Debug, Default)]
pub(crate) struct TrustedKeys {
    /// The minisign public key, as base64 of the minisign text file.
    pub(crate) minisign: String,
    /// ML-DSA-65 public keys, base64.
    pq: Vec<String>,
    pq_required: bool,
}

impl TrustedKeys {
    /// The keys built into this program.
    pub(crate) fn embedded() -> Self {
        Self::from_config(&argus_app::config::manifest()["updater"])
    }

    /// From the `updater` section of resources/app.json.
    pub(crate) fn from_config(updater: &Value) -> Self {
        let pq = updater["pqPubkeys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|key| key.as_str().map(str::to_owned))
            .collect();
        Self {
            minisign: updater["pubkey"].as_str().unwrap_or_default().to_owned(),
            pq,
            pq_required: updater["pqRequired"].as_bool().unwrap_or(false),
        }
    }

    /// As the release workflow checks with them (`--argus-verify-update`):
    /// once a build lists post-quantum keys, their signature is required.
    pub(crate) fn strict(mut self) -> Self {
        self.pq_required |= !self.pq.is_empty();
        self
    }
}

/// An artifact's signatures, as the manifest carries them.
#[derive(Clone, Copy)]
pub(crate) struct Signatures<'a> {
    pub(crate) minisign: &'a str,
    pub(crate) pq: Option<&'a str>,
}

/// Checks both signatures of an update artifact. The error is for the log only.
pub(crate) fn verify_update(
    data: &[u8],
    signatures: Signatures,
    keys: &TrustedKeys,
    artifact: Artifact,
    version: &str,
) -> Result<(), &'static str> {
    verify_signed(data, signatures.minisign, &keys.minisign, version)?;
    verify_pq(data, signatures.pq, keys, artifact, version)
}

fn verify_pq(
    data: &[u8],
    signature: Option<&str>,
    keys: &TrustedKeys,
    artifact: Artifact,
    version: &str,
) -> Result<(), &'static str> {
    if keys.pq.is_empty() {
        return if keys.pq_required {
            Err(SIGNATURE)
        } else {
            Ok(())
        };
    }
    let trusted: Vec<_> = keys
        .pq
        .iter()
        .filter_map(|key| PublicKey::decode(key))
        .collect();
    let checked = match signature {
        Some(signature) => {
            argus_update_signature::verify(&trusted, artifact, version, data, signature)
                .map_err(|e| e.to_string())
        }
        None => Err("no post-quantum signature".to_owned()),
    };
    match checked {
        Ok(key) => {
            log::info!(
                "post-quantum update signature verified: {}, key {key}",
                artifact.label()
            );
            Ok(())
        }
        Err(e) if keys.pq_required => {
            log::warn!("update rejected: {e}: {}", artifact.label());
            Err(SIGNATURE)
        }
        Err(e) => {
            log::warn!(
                "{e}: {}; accepted while post-quantum signatures are optional",
                artifact.label()
            );
            Ok(())
        }
    }
}

/// Checks a minisign signature and the version it was signed for (the
/// trusted comment's `version:`). The error is for the log only.
pub(crate) fn verify_signed(
    data: &[u8],
    signature: &str,
    pubkey: &str,
    version: &str,
) -> Result<(), &'static str> {
    use base64::Engine;
    use minisign_verify::{PublicKey, Signature};
    let failed = || SIGNATURE;
    // Tauri stores both as base64 of the minisign text files.
    let text = |base64: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(base64.trim())
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(failed)
    };
    let key = PublicKey::decode(&text(pubkey)?).map_err(|_| failed())?;
    let signature = Signature::decode(&text(signature)?).map_err(|_| failed())?;
    key.verify(data, &signature, true).map_err(|_| failed())?;
    // Only now is the trusted comment, and the version in it, known to be signed.
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"));
    match signed {
        Some(v) if v.trim_start_matches('v') == version.trim_start_matches('v') => Ok(()),
        _ => Err(failed()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{SIGNATURE, Signatures, TrustedKeys, verify_update};
    use argus_update_signature::{Arch, Artifact, SecretKey};

    // Signed with a throwaway key (`tauri signer generate`), never a release key.
    pub(crate) const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDJDNkMyMzZCOTYwN0Q2MTAKUldRUTFnZVdheU5zTElwbGNISW5BM004RDlaYWhmZ1ZRNkFONXFqdmI0YnY1dnZTMnFhWWdiU3gK";
    pub(crate) const DATA: &[u8] = b"argus signed data";
    /// `DATA`, signed for version 1.2.3.
    pub(crate) const DATA_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRUTFnZVdheU5zTExIN1c3aUMxUE10KzNRblg5eWwvb1J3aFUyZ1VTR1AvdVdTVkxKU1NvL2VRSldYd1FuMjFOUCt6V1dZRmNMNllOM3dwOWdWM3Y2SDRFY2tPekxTM0FVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMTg2NDc3CWZpbGU6ZGF0YS5iaW4JdmVyc2lvbjoxLjIuMwpqVW1oV3FjNEMvSnFqdHJ3bjFYOVVEMlQ3RnY4TVE4eUg2WVN4YXhQeGtTSWhkWXk5SkZ6cFlVaU1LQUNpSGZyYmUwLy9YWHRjYWFOYmhuM0Ixd2hBdz09Cg==";

    /// Keys as resources/app.json lists them: the minisign test key and,
    /// with `pq`, a throwaway ML-DSA key.
    pub(crate) fn keys(pq: Option<&SecretKey>, required: bool) -> TrustedKeys {
        TrustedKeys::from_config(&serde_json::json!({
            "pubkey": TEST_KEY,
            "pqPubkeys": pq.map(|key| vec![key.public_key()]).unwrap_or_default(),
            "pqRequired": required,
        }))
    }

    pub(crate) fn pq_key() -> SecretKey {
        SecretKey::from_seed([3; 32])
    }

    const INSTALLER: Artifact = Artifact::Installer(Arch::X64);

    fn check(keys: &TrustedKeys, pq: Option<&str>) -> Result<(), &'static str> {
        let signatures = Signatures {
            minisign: DATA_SIG,
            pq,
        };
        verify_update(DATA, signatures, keys, INSTALLER, "1.2.3")
    }

    #[test]
    fn builds_without_post_quantum_keys_check_minisign_alone() {
        let keys = keys(None, false);
        assert!(check(&keys, None).is_ok());
        assert!(check(&keys, Some("ignored")).is_ok());
        let tampered = Signatures {
            minisign: DATA_SIG,
            pq: None,
        };
        assert_eq!(
            verify_update(b"argus signed datA", tampered, &keys, INSTALLER, "1.2.3"),
            Err(SIGNATURE)
        );
        // Required without a key to check it with: nothing passes.
        assert_eq!(
            check(
                &TrustedKeys {
                    pq_required: true,
                    ..keys
                },
                None
            ),
            Err(SIGNATURE)
        );
    }

    #[test]
    fn optional_post_quantum_signatures_never_block_an_update() {
        let pq = pq_key();
        let keys = keys(Some(&pq), false);
        let good = pq.sign(INSTALLER, "1.2.3", DATA).unwrap();
        let other_version = pq.sign(INSTALLER, "1.2.4", DATA).unwrap();
        for signature in [Some(good.as_str()), Some(other_version.as_str()), None] {
            assert!(check(&keys, signature).is_ok());
        }
        // The minisign signature is required as ever.
        let tampered = Signatures {
            minisign: DATA_SIG,
            pq: Some(&good),
        };
        assert!(verify_update(DATA, tampered, &keys, INSTALLER, "1.2.4").is_err());
    }

    #[test]
    fn required_post_quantum_signatures_must_pass_beside_minisign() {
        let pq = pq_key();
        let required = keys(Some(&pq), true);
        let good = pq.sign(INSTALLER, "1.2.3", DATA).unwrap();
        assert!(check(&required, Some(&good)).is_ok());
        let wrong_artifact = pq.sign(Artifact::ReleaseNotes, "1.2.3", DATA).unwrap();
        let foreign = SecretKey::from_seed([4; 32])
            .sign(INSTALLER, "1.2.3", DATA)
            .unwrap();
        for signature in [None, Some(wrong_artifact.as_str()), Some(foreign.as_str())] {
            assert_eq!(check(&required, signature), Err(SIGNATURE));
        }
        // The release check requires them once keys are listed.
        let optional = super::TrustedKeys::from_config(&serde_json::json!({
            "pubkey": TEST_KEY,
            "pqPubkeys": [pq.public_key()],
        }));
        assert!(check(&optional, None).is_ok());
        assert_eq!(check(&optional.strict(), None), Err(SIGNATURE));
        assert!(check(&keys(None, false).strict(), None).is_ok());
    }

    /// The normal updater must reject a missing signature even without
    /// the release check's explicit strict mode.
    #[test]
    fn embedded_policy_requires_post_quantum_signatures() {
        assert_eq!(
            super::verify_pq(DATA, None, &TrustedKeys::embedded(), INSTALLER, "1.2.3"),
            Err(SIGNATURE)
        );
    }

    /// The keys this build trusts must all be readable.
    #[test]
    fn embedded_keys_decode() {
        let updater = &argus_app::config::manifest()["updater"];
        assert!(updater["pubkey"].as_str().is_some_and(|k| !k.is_empty()));
        let listed = updater["pqPubkeys"].as_array().cloned().unwrap_or_default();
        assert!(!listed.is_empty(), "missing post-quantum public keys");
        for key in &listed {
            assert!(
                key.as_str()
                    .and_then(argus_update_signature::PublicKey::decode)
                    .is_some(),
                "unreadable post-quantum key in resources/app.json"
            );
        }
    }
}

#[cfg(test)]
mod fuzz {
    use super::tests::{DATA, DATA_SIG, keys, pq_key};
    use super::{Signatures, verify_signed, verify_update};
    use argus_update_signature::{Arch, Artifact};
    use base64::{Engine, engine::general_purpose::STANDARD};

    /// Signatures are read before anything about them is known to be true:
    /// a proxy can send any text.
    #[test]
    fn fuzz_update_signatures() {
        let artifact = Artifact::Installer(Arch::X64);
        let pq = pq_key().sign(artifact, "1.2.3", DATA).unwrap();
        let trusted = keys(Some(&pq_key()), true);
        assert!(
            verify_update(
                DATA,
                Signatures {
                    minisign: DATA_SIG,
                    pq: Some(&pq)
                },
                &trusted,
                artifact,
                "1.2.3"
            )
            .is_ok()
        );
        let plain = STANDARD.decode(DATA_SIG).unwrap();
        argus_fuzz::Fuzz::new(
            "host-update-signatures",
            [
                plain,
                DATA_SIG.as_bytes().to_vec(),
                STANDARD.decode(&pq).unwrap(),
            ],
        )
        .words(&[
            "untrusted comment: ",
            "trusted comment: ",
            "\n",
            "\r\n",
            "\tversion:1.2.3",
            "RUQ",
            "=",
            "é",
        ])
        .run(|input| {
            let whole = STANDARD.encode(input);
            let text = String::from_utf8_lossy(input);
            for minisign in [whole.as_str(), &text] {
                if verify_signed(DATA, minisign, &trusted.minisign, "1.2.3").is_ok() {
                    // All but the untrusted comment is as it was signed.
                    let lines = |base64: &str| {
                        let text =
                            String::from_utf8(STANDARD.decode(base64.trim()).unwrap()).unwrap();
                        text.lines()
                            .skip(1)
                            .take(3)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(lines(minisign), lines(DATA_SIG));
                }
                let _ = verify_signed(DATA, DATA_SIG, minisign, "1.2.3");
                let signatures = Signatures {
                    minisign: DATA_SIG,
                    pq: Some(minisign),
                };
                if verify_update(DATA, signatures, &trusted, artifact, "1.2.3").is_ok() {
                    assert_eq!(
                        STANDARD.decode(minisign.trim()).unwrap(),
                        STANDARD.decode(&pq).unwrap()
                    );
                }
            }
        });
    }
}
