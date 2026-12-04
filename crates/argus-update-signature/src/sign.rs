//! Key generation and signing, for the release signer.

use crate::{Artifact, CONTEXT, Error, KEY_ID_BYTES, KeyId, SECRET_PREFIX, statement};
use base64::{Engine, engine::general_purpose::STANDARD};
use ml_dsa::{B32, Keypair, MlDsa65, SigningKey};
use zeroize::{Zeroize, Zeroizing};

/// An ML-DSA-65 signing key, kept as its 32-byte seed.
pub struct SecretKey {
    key: SigningKey<MlDsa65>,
    id: KeyId,
}

impl SecretKey {
    /// The key a seed expands to. Give it 32 bytes from the system's
    /// random number generator; the same seed always gives the same key.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let mut seed = B32::from(seed);
        let key = SigningKey::<MlDsa65>::from_seed(&seed);
        seed.zeroize();
        let id = KeyId::of(&key.verifying_key().encode());
        Self { key, id }
    }

    /// Reads [`SecretKey::encode`]'s text.
    pub fn decode(text: &str) -> Option<Self> {
        let encoded = text.trim().strip_prefix(SECRET_PREFIX)?;
        let bytes = Zeroizing::new(STANDARD.decode(encoded).ok()?);
        let seed: [u8; 32] = bytes.as_slice().try_into().ok()?;
        Some(Self::from_seed(seed))
    }

    /// The secret key as text, for the signing secret and its offline copy.
    pub fn encode(&self) -> Zeroizing<String> {
        let seed = Zeroizing::new(self.key.to_seed());
        Zeroizing::new(format!(
            "{SECRET_PREFIX}{}",
            STANDARD.encode(seed.as_slice())
        ))
    }

    /// The public key as resources/app.json lists it.
    pub fn public_key(&self) -> String {
        STANDARD.encode(self.key.verifying_key().encode())
    }

    pub fn id(&self) -> KeyId {
        self.id
    }

    /// Signs the statement for `data` (deterministic ML-DSA: the same input
    /// gives the same signature).
    pub fn sign(&self, artifact: Artifact, version: &str, data: &[u8]) -> Result<String, Error> {
        let message = statement(artifact, version, data)?;
        let signature = self
            .key
            .expanded_key()
            .sign_deterministic(&message, CONTEXT)
            .map_err(|_| Error::Invalid)?;
        let mut raw = Vec::with_capacity(KEY_ID_BYTES + crate::SIGNATURE_BYTES);
        raw.extend_from_slice(&self.id.0);
        raw.extend_from_slice(&signature.encode());
        Ok(STANDARD.encode(raw))
    }
}
