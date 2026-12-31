//! Development watcher copies only. scripts/lib/dev-signing.mjs appends
//! tag || P-256 public point (X,Y) || signature (r,s) to the launch copy.
//! The service is installed by copying that same file under administrator
//! control. No user-writable key file is consulted at service startup.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
    BCRYPT_KEY_HANDLE, BCryptDestroyKey, BCryptImportKeyPair, BCryptVerifySignature,
};

use crate::util::{Result, io};

const TAG: &[u8; 16] = b"Argus.Dev.IPC.v1";
const POINT: usize = 64;
const HEADER: usize = TAG.len() + POINT;
const TRAILER: usize = HEADER + 64;

pub(super) struct Session([u8; POINT]);

impl Session {
    /// A plain cargo build keeps exact-image authentication. A damaged
    /// signature cannot establish a new session or change its public key.
    pub(super) fn installed(file: &mut File) -> Result<Option<Self>> {
        let Some((body, proof)) = read_trailer(file)? else {
            return Ok(None);
        };
        let mut point = [0; POINT];
        point.copy_from_slice(&proof[TAG.len()..HEADER]);
        let session = Self(point);
        if !session.verify(file, body, &proof)? {
            return Err(5);
        }
        Ok(Some(session))
    }

    pub(super) fn matches(&self, mut file: File) -> Result<bool> {
        let Some((body, proof)) = read_trailer(&mut file)? else {
            return Ok(false);
        };
        self.verify(&mut file, body, &proof)
    }

    fn verify(&self, file: &mut File, body: u64, proof: &[u8; TRAILER]) -> Result<bool> {
        if self.0 != proof[TAG.len()..HEADER] {
            return Ok(false);
        }
        let mut limited = file.take(body);
        let digest = super::digest(&mut limited)?;
        if limited.limit() != 0 {
            return Err(5);
        }
        let message = Sha256::new()
            .chain_update(&proof[..HEADER])
            .chain_update(digest)
            .finalize();
        Ok(self.valid_signature(&message, &proof[HEADER..]))
    }

    fn valid_signature(&self, message: &[u8], signature: &[u8]) -> bool {
        // BCRYPT_ECCKEY_BLOB has a little-endian header and big-endian X/Y.
        let mut blob = [0u8; 8 + POINT];
        blob[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
        blob[4..8].copy_from_slice(&32u32.to_le_bytes());
        blob[8..].copy_from_slice(&self.0);
        let mut key = BCRYPT_KEY_HANDLE::default();
        unsafe {
            if BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                None,
                BCRYPT_ECCPUBLIC_BLOB,
                &mut key,
                &blob,
                0,
            )
            .is_err()
            {
                return false;
            }
            let status = BCryptVerifySignature(key, None, message, signature, Default::default());
            let _ = BCryptDestroyKey(key);
            status.0 == 0
        }
    }
}

/// Leave the file at zero for both the signature check and the exact path.
fn read_trailer(file: &mut File) -> Result<Option<(u64, [u8; TRAILER])>> {
    let len = file.metadata().map_err(io)?.len();
    if len <= TRAILER as u64 {
        return Ok(None);
    }
    let body = len - TRAILER as u64;
    file.seek(SeekFrom::Start(body)).map_err(io)?;
    let mut proof = [0; TRAILER];
    file.read_exact(&mut proof).map_err(io)?;
    file.rewind().map_err(io)?;
    Ok(proof.starts_with(TAG).then_some((body, proof)))
}
