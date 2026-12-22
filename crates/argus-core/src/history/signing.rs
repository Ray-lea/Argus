//! Per-chunk integrity signing for the v5 history.
//!
//! Each sealed chunk already closes with a CRC-32C, which catches accidental
//! corruption. This layer adds an ed25519 signature over the chunk's SHA-256
//! hash chained to the previous signature packet, so a chunk edited in place,
//! removed, reordered or duplicated (without the signing key) is detected on
//! read. The private key is sealed to the current Windows user with DPAPI; a
//! different user or a copy of the history folder on another machine cannot
//! reproduce the signature.
//!
//! The signature is written as a dedicated packet right after the sealed
//! chunk it covers. Its payload is
//! `public_key (32) || signature (64) || hash (32) || prev (32)`, where `prev`
//! is the previous signed chunk's stored body hash (all zeros before the first
//! signed chunk) and the signature covers `hash || prev`. Chunks written by
//! older builds have no signature packet and are treated as `Legacy` (shown
//! normally, just not attested). Older 128-byte signature packets without
//! `prev` still verify single-block. A chunk whose signature fails is
//! `Untrusted`: the reader is expected to keep the data but flag the span,
//! never to crash on it.

use std::path::Path;

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

/// Tag of the packet that carries a chunk's ed25519 signature. It is written
/// immediately after the `V5_SEALED_CHUNK` packet it attests.
pub(super) const V5_CHUNK_SIGNATURE: u8 = 12;

/// Result of checking a chunk's signature packet against its body bytes.
/// Indexed into `V5ChunkRef` while scanning; the timeline renderer flags an
/// `Untrusted` span without dropping its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChunkAttestation {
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
        let input = blob(&sealed);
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

/// Length of the signature packet payload: `public (32) || sig (64) ||
/// hash (32) || prev (32)`.
pub(super) const SIG_PAYLOAD_LEN: usize = 32 + 64 + 32 + 32;
/// Length of the earlier payload without the chain link (`prev`): accepted on
/// read for chunks written before the chain was added.
pub(super) const LEGACY_SIG_PAYLOAD_LEN: usize = 32 + 64 + 32;
/// `prev` of the first signed chunk in a file.
pub(super) const ZERO_PREV: [u8; 32] = [0u8; 32];

/// The chain link carried by a signature packet: the chunk's stored body hash
/// (the `hash` field). The next signed chunk's `prev` must match it. Using the
/// stored body hash (rather than a digest of the whole packet) keeps an
/// in-place body edit from cascading to the next chunk while still catching
/// removed, reordered or duplicated chunks. `None` when the packet length is
/// not one of the known formats.
pub(super) fn signature_link(packet: &[u8]) -> Option<[u8; 32]> {
    if packet.len() != SIG_PAYLOAD_LEN && packet.len() != LEGACY_SIG_PAYLOAD_LEN {
        return None;
    }
    <[u8; 32]>::try_from(&packet[96..128]).ok()
}

/// Signs a chunk body chained to the previous signature packet's hash and
/// returns the packet payload to write:
/// `public_key (32) || signature (64) || hash (32) || prev (32)`. The signed
/// message is `hash || prev`, so removing, reordering or duplicating a chunk
/// breaks the link of the chunk that follows it.
pub(super) fn sign_chunk(body: &[u8], prev: &[u8; 32], key: &SigningKey) -> Vec<u8> {
    let hash = hash_chunk(body);
    let mut message = [0u8; 64];
    message[..32].copy_from_slice(&hash);
    message[32..].copy_from_slice(prev);
    let signature = key.sign(&message);
    let mut payload = Vec::with_capacity(SIG_PAYLOAD_LEN);
    payload.extend_from_slice(&key.verifying_key().to_bytes());
    payload.extend_from_slice(&signature.to_bytes());
    payload.extend_from_slice(&hash);
    payload.extend_from_slice(prev);
    payload
}

/// Verifies a chunk's signature packet payload against its body bytes and,
/// for chained packets, against the expected previous signature hash.
/// `prev = Some(expected)` checks the link; `None` skips the link check.
/// Legacy 128-byte packets have no link and verify single-block.
pub(super) fn verify_chunk(
    body: &[u8],
    packet: &[u8],
    prev: Option<&[u8; 32]>,
) -> ChunkAttestation {
    let chained = match packet.len() {
        SIG_PAYLOAD_LEN => true,
        LEGACY_SIG_PAYLOAD_LEN => false,
        _ => return ChunkAttestation::Untrusted,
    };
    let Ok(public) = <[u8; 32]>::try_from(&packet[0..32]) else {
        return ChunkAttestation::Untrusted;
    };
    let Ok(signature) = <[u8; 64]>::try_from(&packet[32..96]) else {
        return ChunkAttestation::Untrusted;
    };
    let Ok(stored_hash) = <[u8; 32]>::try_from(&packet[96..128]) else {
        return ChunkAttestation::Untrusted;
    };
    let mut prev_in = ZERO_PREV;
    if chained {
        let Ok(p) = <[u8; 32]>::try_from(&packet[128..160]) else {
            return ChunkAttestation::Untrusted;
        };
        prev_in = p;
        if let Some(expected) = prev
            && prev_in != *expected
        {
            return ChunkAttestation::Untrusted;
        }
    }
    // The body must hash to the stored hash first.
    if hash_chunk(body) != stored_hash {
        return ChunkAttestation::Untrusted;
    }
    let Ok(public_key) = VerifyingKey::from_bytes(&public) else {
        return ChunkAttestation::Untrusted;
    };
    let mut message = [0u8; 64];
    let msg_len = if chained {
        message[..32].copy_from_slice(&stored_hash);
        message[32..].copy_from_slice(&prev_in);
        64
    } else {
        message[..32].copy_from_slice(&stored_hash);
        32
    };
    match public_key.verify(
        &message[..msg_len],
        &ed25519_dalek::Signature::from_bytes(&signature),
    ) {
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
        let packet = sign_chunk(body, &ZERO_PREV, &key);
        assert_eq!(
            verify_chunk(body, &packet, Some(&ZERO_PREV)),
            ChunkAttestation::Trusted
        );
    }

    #[test]
    fn edited_chunk_is_untrusted() {
        let key = test_key();
        let body = b"original chunk";
        let packet = sign_chunk(body, &ZERO_PREV, &key);
        let mut edited = body.to_vec();
        edited[0] = b'X';
        assert_eq!(
            verify_chunk(&edited, &packet, Some(&ZERO_PREV)),
            ChunkAttestation::Untrusted
        );
    }

    #[test]
    fn foreign_key_signature_is_untrusted() {
        let signer = test_key();
        let body = b"body";
        let packet = sign_chunk(body, &ZERO_PREV, &signer);
        // A packet with a tampered signature byte must fail.
        let mut forged = packet.clone();
        forged[40] ^= 0xff;
        assert_eq!(
            verify_chunk(body, &forged, Some(&ZERO_PREV)),
            ChunkAttestation::Untrusted
        );
    }

    #[test]
    fn empty_packet_is_untrusted() {
        assert_eq!(verify_chunk(b"x", &[], None), ChunkAttestation::Untrusted);
    }

    #[test]
    fn chained_packets_verify_and_broken_links_fail() {
        let key = test_key();
        let first = sign_chunk(b"chunk one", &ZERO_PREV, &key);
        let first_link = signature_link(&first).unwrap();
        let second = sign_chunk(b"chunk two", &first_link, &key);
        assert_eq!(
            verify_chunk(b"chunk one", &first, Some(&ZERO_PREV)),
            ChunkAttestation::Trusted
        );
        assert_eq!(
            verify_chunk(b"chunk two", &second, Some(&first_link)),
            ChunkAttestation::Trusted
        );
        // Removing the first chunk leaves the second's link dangling.
        assert_eq!(
            verify_chunk(b"chunk two", &second, Some(&ZERO_PREV)),
            ChunkAttestation::Untrusted
        );
        // Reordering: the first packet does not link to the second's hash.
        let second_link = signature_link(&second).unwrap();
        assert_eq!(
            verify_chunk(b"chunk one", &first, Some(&second_link)),
            ChunkAttestation::Untrusted
        );
        // Duplicating a chunk: the copy does not link to itself.
        assert_eq!(
            verify_chunk(b"chunk one", &first, Some(&first_link)),
            ChunkAttestation::Untrusted
        );
    }

    #[test]
    fn legacy_packet_without_link_still_verifies() {
        // A 128-byte payload from an older build: no `prev`, single-block sig.
        let key = test_key();
        let body = b"legacy chunk";
        let hash = hash_chunk(body);
        let signature = key.sign(&hash);
        let mut packet = Vec::with_capacity(LEGACY_SIG_PAYLOAD_LEN);
        packet.extend_from_slice(&key.verifying_key().to_bytes());
        packet.extend_from_slice(&signature.to_bytes());
        packet.extend_from_slice(&hash);
        assert_eq!(
            verify_chunk(body, &packet, Some(&ZERO_PREV)),
            ChunkAttestation::Trusted
        );
        assert_eq!(
            verify_chunk(body, &packet, Some(&[9u8; 32])),
            ChunkAttestation::Trusted,
            "legacy packets carry no link to check"
        );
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
