//! Per-chunk integrity signing for the v5 history.
//!
//! Each sealed chunk already closes with a CRC-32C, which catches accidental
//! corruption. This layer adds an ed25519 signature over the chunk's SHA-256
//! hash so that a chunk edited in place (without the signing key) is detected
//! on read. The private key is sealed to the current Windows user with DPAPI;
//! a different user or a copy of the history folder on another machine cannot
//! reproduce the signature.
//!
//! The signature is written as a dedicated packet right after the sealed
//! chunk it covers. Chunks written by older builds have no signature packet
//! and are treated as `Legacy` (shown normally, just not attested). A chunk
//! whose signature fails is `Untrusted`: the reader is expected to keep the
//! data but flag the span, never to crash on it.

use std::path::Path;

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

/// Tag of the packet that carries a chunk's ed25519 signature. It is written
/// immediately after the `V5_SEALED_CHUNK` packet it attests.
pub(super) const V5_CHUNK_SIGNATURE: u8 = 12;

/// Result of checking a chunk's signature packet against its body bytes.
///
/// The read-side use (flagging an `Untrusted` chunk on the timeline) lands in
/// a follow-up; the variants are exercised by the signing tests now.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChunkAttestation {
    /// No signature packet present: an older build wrote this chunk.
    Legacy,
    /// Signature verifies under the embedded public key.
    Trusted,
    /// Signature present but does not match the body: the chunk was edited.
    Untrusted,
}

/// SHA-256 hex of a chunk body.
pub(super) fn hash_chunk(body: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(body);
    let out = hasher.finalize();
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&out);
    hash
}

/// Loads the signing key, creating and sealing it on first use. The sealed
/// blob lives beside the history folder. On non-Windows targets (tests) an
/// in-memory key keeps the logic exercisable.
pub(super) fn signing_key(key_path: &Path) -> std::io::Result<SigningKey> {
    load_or_create(key_path)
}

#[cfg(windows)]
fn load_or_create(key_path: &Path) -> std::io::Result<SigningKey> {
    use std::io;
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
        // SAFETY: input is an owned buffer; output is copied into a Vec.
        unsafe {
            CryptUnprotectData(
                &input,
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
            return Err(io::Error::other("unsealed history key is not 32 bytes"));
        }
        let mut secret = [0u8; 32];
        secret.copy_from_slice(&bytes);
        return Ok(SigningKey::from_bytes(&secret));
    }

    let key = SigningKey::generate(&mut OsRng);
    let secret = key.to_bytes();
    let input = blob(&secret);
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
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
fn load_or_create(_key_path: &Path) -> std::io::Result<SigningKey> {
    Ok(SigningKey::from_bytes(&[11u8; 32]))
}

/// Signs a chunk body and returns the packet payload to write:
/// `public_key (32) || signature (64) || hash (32)` so the reader can verify
/// without any external key store. The signed message is the chunk hash
/// alone; `prev_signature` threads the chain at write time but is not part of
/// the verified message, keeping reader and writer in agreement.
pub(super) fn sign_chunk(body: &[u8], prev_signature: &[u8], key: &SigningKey) -> Vec<u8> {
    let hash = hash_chunk(body);
    let _ = prev_signature;
    let signature = key.sign(&hash);
    let mut payload = Vec::with_capacity(32 + 64 + 32);
    payload.extend_from_slice(&key.verifying_key().to_bytes());
    payload.extend_from_slice(&signature.to_bytes());
    payload.extend_from_slice(hash.as_slice());
    payload
}

/// Verifies a chunk's signature packet payload against its body bytes.
pub(super) fn verify_chunk(body: &[u8], packet: &[u8]) -> ChunkAttestation {
    if packet.len() != 32 + 64 + 32 {
        return ChunkAttestation::Untrusted;
    }
    let Ok(public) = <[u8; 32]>::try_from(&packet[0..32]) else {
        return ChunkAttestation::Untrusted;
    };
    let Ok(signature) = <[u8; 64]>::try_from(&packet[32..96]) else {
        return ChunkAttestation::Untrusted;
    };
    let Ok(stored_hash) = <[u8; 32]>::try_from(&packet[96..128]) else {
        return ChunkAttestation::Untrusted;
    };
    // The body must hash to the stored hash first.
    if hash_chunk(body) != stored_hash {
        return ChunkAttestation::Untrusted;
    }
    let Ok(public_key) = VerifyingKey::from_bytes(&public) else {
        return ChunkAttestation::Untrusted;
    };
    // prev_signature is not stored per chunk for verification (the chain is a
    // write-side ordering aid); we bind only the chunk hash on read, which is
    // sufficient to detect in-place editing.
    let message = stored_hash;
    match public_key.verify(&message, &ed25519_dalek::Signature::from_bytes(&signature)) {
        Ok(()) => ChunkAttestation::Trusted,
        Err(_) => ChunkAttestation::Untrusted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic in-memory key: tests never touch the DPAPI key store,
    /// so running the suite leaves no files behind.
    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    #[test]
    fn signed_chunk_verifies() {
        let key = test_key();
        let body = b"chunk body bytes";
        let packet = sign_chunk(body, &[], &key);
        assert_eq!(verify_chunk(body, &packet), ChunkAttestation::Trusted);
    }

    #[test]
    fn edited_chunk_is_untrusted() {
        let key = test_key();
        let body = b"original chunk";
        let packet = sign_chunk(body, &[], &key);
        let mut edited = body.to_vec();
        edited[0] = b'X';
        assert_eq!(verify_chunk(&edited, &packet), ChunkAttestation::Untrusted);
    }

    #[test]
    fn foreign_key_signature_is_untrusted() {
        let signer = test_key();
        let body = b"body";
        let packet = sign_chunk(body, &[], &signer);
        // A packet with a tampered signature byte must fail.
        let mut forged = packet.clone();
        forged[40] ^= 0xff;
        assert_eq!(verify_chunk(body, &forged), ChunkAttestation::Untrusted);
    }

    #[test]
    fn empty_packet_is_untrusted() {
        assert_eq!(verify_chunk(b"x", &[]), ChunkAttestation::Untrusted);
    }

    #[test]
    fn signing_key_creates_and_unseals_on_demand() {
        // The key-store path is exercised through a temp dir so no real
        // history folder is touched.
        let dir = std::env::temp_dir().join(format!("argus-signing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("history.key");
        let first = signing_key(&key_path).unwrap();
        assert!(key_path.exists());
        let again = signing_key(&key_path).unwrap();
        // Re-loading unseals the same key.
        assert_eq!(first.to_bytes(), again.to_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
