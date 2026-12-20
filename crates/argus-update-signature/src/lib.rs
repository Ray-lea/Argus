//! Post-quantum signatures of Argus updates.
//!
//! Every installer and the release notes an update shows carry a minisign
//! (Ed25519) signature. This crate adds an ML-DSA-65 (FIPS 204) signature
//! beside it; once the app requires both, a break of either algorithm alone
//! (Ed25519 by a quantum computer, a flaw in the young ML-DSA code) is not
//! enough to sign an update.
//!
//! The signature covers a short statement instead of the file: what kind of
//! artifact it is (the installer for one architecture, or the release notes),
//! its version and the file's SHA-512, so it cannot vouch for another version
//! or architecture. It is pure ML-DSA with the context string [`CONTEXT`],
//! which OpenSSL checks the same way: `scripts/release.mjs` verifies every
//! signature with Node's `crypto.verify` as an independent second
//! implementation.
//!
//! Text forms: a public key is the base64 of its 1952-byte encoding. A
//! signature is the base64 of the signing key's 8-byte id followed by the
//! 3309-byte signature. A secret key is [`SECRET_PREFIX`] followed by the
//! base64 of the key's 32-byte seed (FIPS 204 ξ).

use base64::{Engine, engine::general_purpose::STANDARD};
use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};
use std::fmt;

/// FIPS 204 context string: binds every signature to this use and format.
pub const CONTEXT: &[u8] = b"argus-update-v1";
pub const PUBLIC_KEY_BYTES: usize = 1952;
pub const SIGNATURE_BYTES: usize = 3309;
const KEY_ID_BYTES: usize = 8;
/// What a secret key's text starts with, so it is not taken for the minisign key.
pub const SECRET_PREFIX: &str = "argus-ml-dsa-65-seed:";

/// The architecture an installer is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
}

impl Arch {
    /// The architecture this program was built for.
    pub const fn current() -> Self {
        if cfg!(target_arch = "aarch64") {
            Self::Arm64
        } else {
            Self::X64
        }
    }

    /// The architecture of an update manifest's platform entry
    /// (`windows-x86_64`, `windows-aarch64-nsis`, …).
    pub fn of_platform(key: &str) -> Option<Self> {
        let rest = key.strip_prefix("windows-")?;
        let arch = rest.strip_suffix("-nsis").unwrap_or(rest);
        match arch {
            "x86_64" => Some(Self::X64),
            "aarch64" => Some(Self::Arm64),
            _ => None,
        }
    }
}

/// What a signature vouches for besides the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Artifact {
    Installer(Arch),
    ReleaseNotes,
}

impl Artifact {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Installer(Arch::X64) => "windows-x86_64-installer",
            Self::Installer(Arch::Arm64) => "windows-aarch64-installer",
            Self::ReleaseNotes => "release-notes",
        }
    }

    /// The artifact a release file holds, by the name the release workflow
    /// gives it (`Argus_<version>_x64-setup.exe`, `release-notes.json`,
    /// `release-notes.<locale>.json`). `scripts/lib/update-signature.mjs`
    /// applies the same rule.
    pub fn of_file_name(name: &str) -> Option<Self> {
        if name.ends_with("_x64-setup.exe") {
            Some(Self::Installer(Arch::X64))
        } else if name.ends_with("_arm64-setup.exe") {
            Some(Self::Installer(Arch::Arm64))
        } else if name == "release-notes.json"
            || name
                .strip_prefix("release-notes.")
                .and_then(|rest| rest.strip_suffix(".json"))
                .is_some_and(is_locale)
        {
            Some(Self::ReleaseNotes)
        } else {
            None
        }
    }
}

/// A language tag as the release names files by it: `de-DE`, `zh-TW`.
pub fn is_locale(tag: &str) -> bool {
    tag.split_once('-').is_some_and(|(language, region)| {
        (2..=3).contains(&language.len())
            && language.bytes().all(|b| b.is_ascii_lowercase())
            && region.len() == 2
            && region.bytes().all(|b| b.is_ascii_uppercase())
    })
}

/// Why a signature did not pass, in fixed English words for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a signature (or key) of this format.
    Malformed,
    /// Made with a key this program does not trust.
    UnknownKey,
    /// Not valid for these bytes, this artifact or this version.
    Invalid,
    /// The version cannot be part of a statement.
    InvalidVersion,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "malformed post-quantum signature",
            Self::UnknownKey => "post-quantum signature from an unknown key",
            Self::Invalid => "post-quantum signature does not match",
            Self::InvalidVersion => "invalid version for a post-quantum signature",
        })
    }
}

impl std::error::Error for Error {}

/// The first 8 bytes of the SHA-256 of a public key's encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyId([u8; KEY_ID_BYTES]);

impl KeyId {
    fn of(encoded: &[u8]) -> Self {
        let hash = Sha256::digest(encoded);
        let mut id = [0; KEY_ID_BYTES];
        id.copy_from_slice(&hash[..KEY_ID_BYTES]);
        Self(id)
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// A public key the program trusts, from resources/app.json.
pub struct PublicKey {
    id: KeyId,
    key: Box<VerifyingKey<MlDsa65>>,
}

impl PublicKey {
    pub fn decode(text: &str) -> Option<Self> {
        let bytes = STANDARD.decode(text.trim()).ok()?;
        let encoded = EncodedVerifyingKey::<MlDsa65>::try_from(bytes.as_slice()).ok()?;
        Some(Self {
            id: KeyId::of(&bytes),
            key: Box::new(VerifyingKey::decode(&encoded)),
        })
    }

    pub fn id(&self) -> KeyId {
        self.id
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.id)
    }
}

/// What is signed: the artifact, its version (without a leading `v`) and
/// the SHA-512 of its bytes, one `name:value` line each.
pub fn statement(artifact: Artifact, version: &str, data: &[u8]) -> Result<Vec<u8>, Error> {
    let version = version.strip_prefix('v').unwrap_or(version);
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+');
    if version.is_empty() || version.len() > 64 || !version.chars().all(plain) {
        return Err(Error::InvalidVersion);
    }
    let digest = Sha512::digest(data);
    let mut text = format!("artifact:{}\nversion:{version}\nsha512:", artifact.label());
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text.push('\n');
    Ok(text.into_bytes())
}

/// Checks a signature against the trusted keys; returns the key that made it.
pub fn verify(
    keys: &[PublicKey],
    artifact: Artifact,
    version: &str,
    data: &[u8],
    signature: &str,
) -> Result<KeyId, Error> {
    let raw = STANDARD
        .decode(signature.trim())
        .map_err(|_| Error::Malformed)?;
    if raw.len() != KEY_ID_BYTES + SIGNATURE_BYTES {
        return Err(Error::Malformed);
    }
    let (id, signature) = raw.split_at(KEY_ID_BYTES);
    let key = keys
        .iter()
        .find(|key| key.id.0 == id)
        .ok_or(Error::UnknownKey)?;
    let signature = Signature::<MlDsa65>::try_from(signature).map_err(|_| Error::Malformed)?;
    let message = statement(artifact, version, data)?;
    if key.key.verify_with_context(&message, CONTEXT, &signature) {
        Ok(key.id)
    } else {
        Err(Error::Invalid)
    }
}

#[cfg(feature = "sign")]
mod sign;
#[cfg(feature = "sign")]
pub use sign::SecretKey;
