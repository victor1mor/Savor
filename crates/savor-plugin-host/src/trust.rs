use ed25519_dalek::{Signature, Verifier, VerifyingKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustLevel {
    Official,
    Verified,
    Local,
}

pub struct TrustManager {
    official_key: Option<VerifyingKey>,
}

impl TrustManager {
    pub fn new(official_pubkey_bytes: Option<&[u8]>) -> anyhow::Result<Self> {
        let official_key = if let Some(b) = official_pubkey_bytes {
            let key = VerifyingKey::try_from(b)
                .map_err(|e| anyhow::anyhow!("Invalid official key: {e}"))?;
            Some(key)
        } else {
            None
        };
        Ok(Self { official_key })
    }

    pub fn verify_signature(&self, wasm_bytes: &[u8], signature_bytes: &[u8]) -> TrustLevel {
        if let Some(key) = &self.official_key {
            if let Ok(sig) = Signature::from_slice(signature_bytes) {
                if key.verify(wasm_bytes, &sig).is_ok() {
                    return TrustLevel::Official;
                }
            }
        }
        TrustLevel::Local
    }
}
