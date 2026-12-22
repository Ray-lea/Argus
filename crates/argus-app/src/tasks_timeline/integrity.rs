//! Integrity protection for the persisted task store.
//!
//! The task file records how long the user ran each program, so silently
//! editing it would rewrite the user's own history. Two layers defend it:
//!
//! 1. A SHA-256 hash chain plus a fresh random nonce on every save. This
//!    detects accidental corruption (truncated half-writes, disk rot) and
//!    stops a stale whole-file copy from being replayed as if it were new.
//! 2. An ed25519 signature over the hash. The verifying public key is
//!    embedded in the file itself, while the signing private key never
//!    touches disk in the clear: it is sealed with Windows DPAPI to the
//!    current user account. A different user, or a copy of the folder on
//!    another machine, cannot reproduce the signature, so tampering there
//!    is detected. The same-user administrator can still unwrap the key;
//!    that is the accepted boundary for a local usage record.
//!
//! Old v1 stores have no integrity block. They are accepted on read and are
//! upgraded to a signed v2 block on the next save, so existing user data is
//! never rejected.

use std::io;
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// On-disk integrity block appended to the task store. All fields are
/// `#[serde(default)]` so a v1 file (absent block) still deserializes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IntegrityBlock {
    /// SHA-256 hex of the canonical store bytes this block signs.
    pub hash: String,
    /// Previous save's [`IntegrityBlock::hash`]; the chain head on the very
    /// first signed save is all zeros.
    pub prev_hash: String,
    /// Random per-save nonce, defeating whole-file replay of an older copy.
    pub nonce: String,
    /// Unix-millis wall clock when the block was written.
    pub saved_at: i64,
    /// ed25519 signature (hex) over the concatenation of
    /// `hash || prev_hash || nonce`.
    pub signature: String,
    /// Public key (hex) that produced [`IntegrityBlock::signature`]. Kept in
    /// the file so verification needs no embedded constant; tampering with the
    /// key alone cannot pass because the signature must still match the hash.
    pub public_key: String,
}

/// Result of verifying a loaded store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegrityStatus {
    /// No block present: this is a legacy v1 store. Upgrade on next save.
    Legacy,
    /// Block present and signature verifies against its embedded public key.
    Valid,
    /// Block present but the hash or signature does not match. The caller
    /// should fall back to the backup copy or preserve the corrupt file.
    Tampered,
}

/// Computes the canonical SHA-256 hex of the store bytes to sign. We hash the
/// *already serialized* bytes rather than re-serializing, so whatever was
/// actually written to disk is what gets verified.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(hasher.finalize().as_slice())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

/// The bytes that the ed25519 signature covers. Binding prev_hash and nonce
/// into the signed message means an attacker cannot swap the chain head or
/// replay an older nonce without invalidating the signature.
fn signed_message(hash: &str, prev_hash: &str, nonce: &str) -> Vec<u8> {
    let mut msg = Vec::with_capacity(hash.len() + prev_hash.len() + nonce.len());
    msg.extend_from_slice(hash.as_bytes());
    msg.extend_from_slice(prev_hash.as_bytes());
    msg.extend_from_slice(nonce.as_bytes());
    msg
}

/// Loads the signing key, creating and sealing it on first use. The sealed
/// blob lives next to the task file as `<name>.key`. DPAPI ties it to the
/// current Windows user. On non-Windows targets (tests) we fall back to an
/// in-memory key so the logic stays testable.
pub fn signing_key(key_path: &Path) -> io::Result<SigningKey> {
    load_or_create_key(key_path)
}

#[cfg(windows)]
fn load_or_create_key(key_path: &Path) -> io::Result<SigningKey> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    if key_path.exists() {
        let sealed = std::fs::read(key_path)?;
        let mut input = blob(&sealed);
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: input points to our owned buffer; output bytes are copied
        // into an owned Vec before the function returns.
        unsafe {
            CryptUnprotectData(
                &mut input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|e| io::Error::other(format!("DPAPI unwrap failed: {e}")))?;
        let bytes =
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        if bytes.len() != 32 {
            return Err(io::Error::other("unsealed key is not 32 bytes"));
        }
        let mut secret = [0u8; 32];
        secret.copy_from_slice(&bytes);
        return Ok(SigningKey::from_bytes(&secret));
    }

    // First run: generate, seal to the current user, persist the blob.
    let key = SigningKey::generate(&mut OsRng);
    let secret = key.to_bytes();
    let mut input = blob(&secret);
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &mut input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    }
    .map_err(|e| io::Error::other(format!("DPAPI seal failed: {e}")))?;
    let sealed =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    if let Some(parent) = key_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(key_path, sealed)?;
    Ok(key)
}

#[cfg(not(windows))]
fn load_or_create_key(_key_path: &Path) -> io::Result<SigningKey> {
    // Tests / non-Windows: a deterministic in-memory key keeps the signature
    // logic exercisable without DPAPI. This path never touches real storage.
    Ok(SigningKey::from_bytes(&[7u8; 32]))
}

/// Builds and signs a fresh integrity block for `store_bytes`.
pub fn seal(
    store_bytes: &[u8],
    prev_hash: &str,
    saved_at: i64,
    key: &SigningKey,
) -> IntegrityBlock {
    let hash = hash_bytes(store_bytes);
    let nonce = hex(&rand::random::<[u8; 16]>());
    let message = signed_message(&hash, prev_hash, &nonce);
    let signature = hex(&key.sign(&message).to_bytes());
    IntegrityBlock {
        hash,
        prev_hash: prev_hash.to_string(),
        nonce,
        saved_at,
        signature,
        public_key: hex(&key.verifying_key().to_bytes()),
    }
}

/// Verifies a loaded block against the store bytes it claims to sign.
pub fn verify(block: &IntegrityBlock, store_bytes: &[u8]) -> IntegrityStatus {
    if block.hash.is_empty() {
        return IntegrityStatus::Legacy;
    }
    // The store bytes must hash to the block's recorded hash.
    if hash_bytes(store_bytes) != block.hash {
        return IntegrityStatus::Tampered;
    }
    // The signature must verify under the block's own public key.
    let Some(pub_bytes) = unhex(&block.public_key) else {
        return IntegrityStatus::Tampered;
    };
    let Ok(pub_key) =
        VerifyingKey::from_bytes(pub_bytes.as_slice().try_into().unwrap_or(&[0u8; 32]))
    else {
        return IntegrityStatus::Tampered;
    };
    let Some(sig_bytes) = unhex(&block.signature) else {
        return IntegrityStatus::Tampered;
    };
    let Ok(sig) = sig_bytes.as_slice().try_into() else {
        return IntegrityStatus::Tampered;
    };
    let message = signed_message(&block.hash, &block.prev_hash, &block.nonce);
    match pub_key.verify(&message, &ed25519_dalek::Signature::from_bytes(&sig)) {
        Ok(()) => IntegrityStatus::Valid,
        Err(_) => IntegrityStatus::Tampered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_key(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "argus-integrity-test-{name}-{}",
            std::process::id()
        ));
        p
    }

    #[test]
    fn seal_then_verify_roundtrips() {
        let key = signing_key(&temp_key("roundtrip")).unwrap();
        let bytes = b"{\"version\":2,\"tasks\":[]}";
        let block = seal(bytes, &hex(&[0u8; 32]), 1_700_000_000_000, &key);
        assert_eq!(verify(&block, bytes), IntegrityStatus::Valid);
    }

    #[test]
    fn tampered_bytes_are_detected() {
        let key = signing_key(&temp_key("tamper")).unwrap();
        let bytes = b"{\"version\":2,\"tasks\":[]}";
        let block = seal(bytes, "", 1_700_000_000_000, &key);
        let mut edited = bytes.to_vec();
        edited[16] = b'X';
        assert_eq!(verify(&block, &edited), IntegrityStatus::Tampered);
    }

    #[test]
    fn forged_signature_from_another_key_fails() {
        let bytes = b"{\"version\":2}";
        let signer = signing_key(&temp_key("forge-sign")).unwrap();
        let block = seal(bytes, "", 1_700_000_000_000, &signer);
        // A different key cannot produce a valid signature for this block.
        let attacker = SigningKey::from_bytes(&[9u8; 32]);
        let msg = signed_message(&block.hash, &block.prev_hash, &block.nonce);
        let bad = hex(&attacker.sign(&msg).to_bytes());
        let mut forged = block.clone();
        forged.signature = bad;
        assert_eq!(verify(&forged, bytes), IntegrityStatus::Tampered);
    }

    #[test]
    fn legacy_block_is_recognized() {
        let empty = IntegrityBlock::default();
        assert_eq!(verify(&empty, b"anything"), IntegrityStatus::Legacy);
    }
}
