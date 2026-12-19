//! Consolidated cryptographic primitives backed by `aws-lc-rs` (TLS, WebRTC,
//! AEAD, HMAC, SHA-1/SHA-256), `ed25519-dalek` (validated Ed25519 curve decoding
//! and strict verification), and OS CSPRNG (`getrandom`).
use aws_lc_rs::digest::{self, Context};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

pub use aws_lc_rs::{aead, hmac};

pub fn fill_random(dest: &mut [u8]) {
    getrandom::fill(dest).expect("operating system CSPRNG unavailable");
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    fill_random(&mut bytes);
    bytes
}

pub fn random_u64() -> u64 {
    u64::from_ne_bytes(random_bytes::<8>())
}

#[derive(Clone)]
pub struct Sha1(Context);

impl Default for Sha1 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha1 {
    pub fn new() -> Self {
        Self(Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY))
    }

    pub fn update(&mut self, data: impl AsRef<[u8]>) {
        self.0.update(data.as_ref());
    }

    pub fn finalize(self) -> [u8; 20] {
        self.0
            .finish()
            .as_ref()
            .try_into()
            .expect("SHA-1 digest is 20 bytes")
    }

    #[cfg(test)]
    pub fn digest(data: impl AsRef<[u8]>) -> [u8; 20] {
        digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, data.as_ref())
            .as_ref()
            .try_into()
            .expect("SHA-1 digest is 20 bytes")
    }
}

#[derive(Clone)]
pub struct Sha256(Context);

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self(Context::new(&digest::SHA256))
    }

    pub fn update(&mut self, data: impl AsRef<[u8]>) {
        self.0.update(data.as_ref());
    }

    pub fn finalize(self) -> [u8; 32] {
        self.0
            .finish()
            .as_ref()
            .try_into()
            .expect("SHA-256 digest is 32 bytes")
    }

    pub fn digest(data: impl AsRef<[u8]>) -> [u8; 32] {
        digest::digest(&digest::SHA256, data.as_ref())
            .as_ref()
            .try_into()
            .expect("SHA-256 digest is 32 bytes")
    }
}

/// Ed25519 signing key. Deliberately omits `Debug` so key material never enters logs.
#[derive(Clone)]
pub struct Ed25519SigningKey(SigningKey);

impl Ed25519SigningKey {
    pub fn from_bytes(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message).to_bytes()
    }

    pub fn verifying_key(&self) -> Ed25519VerifyingKey {
        Ed25519VerifyingKey(self.0.verifying_key())
    }
}

/// Validated Ed25519 public verifying key enforcing curve membership at decode
/// time and `verify_strict` (rejecting small-order keys/R and non-canonical S/R).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ed25519VerifyingKey(VerifyingKey);

impl Ed25519VerifyingKey {
    pub fn from_bytes(bytes: &[u8; 32]) -> anyhow::Result<Self> {
        let key = VerifyingKey::from_bytes(bytes)
            .map_err(|_| anyhow::anyhow!("invalid Ed25519 public key"))?;
        anyhow::ensure!(!key.is_weak(), "weak Ed25519 public key");
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    pub fn verify(&self, message: &[u8], signature: &[u8]) -> anyhow::Result<()> {
        let signature = Signature::from_slice(signature)
            .map_err(|_| anyhow::anyhow!("invalid Ed25519 signature length"))?;
        self.0
            .verify_strict(message, &signature)
            .map_err(|_| anyhow::anyhow!("Ed25519 signature verification failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
        bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn sha1_and_sha256_match_standard_vectors() {
        assert_eq!(
            hex_digest(Sha1::digest(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        let mut s1 = Sha1::new();
        s1.update(b"a");
        s1.update(b"bc");
        assert_eq!(
            hex_digest(s1.finalize()),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex_digest(Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut s2 = Sha256::new();
        s2.update(b"a");
        s2.update(b"bc");
        assert_eq!(
            hex_digest(s2.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn ed25519_validates_curve_membership_rejects_weak_keys_and_verifies_strictly() {
        let seed = [7u8; 32];
        let signing = Ed25519SigningKey::from_bytes(&seed);
        assert_eq!(signing.to_bytes(), seed);
        let verifying = signing.verifying_key();
        let sig = signing.sign(b"operalibre-test");
        assert!(verifying.verify(b"operalibre-test", &sig).is_ok());
        assert!(verifying.verify(b"tampered", &sig).is_err());

        // Identity (small-order) and non-curve 32-byte value (y = 2 has no x on Ed25519).
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(Ed25519VerifyingKey::from_bytes(&identity).is_err());

        let mut not_on_curve = [0u8; 32];
        not_on_curve[0] = 2;
        assert!(Ed25519VerifyingKey::from_bytes(&not_on_curve).is_err());

        // Non-canonical y = p = 2^255 - 19.
        let mut y_eq_p = [0xffu8; 32];
        y_eq_p[0] = 0xed;
        y_eq_p[31] = 0x7f;
        assert!(Ed25519VerifyingKey::from_bytes(&y_eq_p).is_err());
    }
}
