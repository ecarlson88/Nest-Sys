//! Package signing: Ed25519 over `manifest.json`, with keys and signatures
//! as base64 text (a private key file holds its 32-byte seed, a public one
//! the 32-byte key, a signature the 64 bytes), as the app's own bundles.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

use super::{err, Error, Result};

/// The public keys whose signature a unit accepts with
/// `--require-signature`, as base64 text. With none, it accepts no package.
pub const TRUSTED: &[&str] = &[
    // Erik's app signing key (2026-12-02).
    "rpM4ki72TzpUI5tnFdb21GUx6cpR6hMeR/0jcfLttTY=",
];

/// A private key, as its 32-byte seed in base64.
pub fn signing_key(text: &str) -> Result<SigningKey> {
    match STANDARD.decode(text.trim()).ok().and_then(|seed| <[u8; 32]>::try_from(seed).ok()) {
        Some(seed) => Ok(SigningKey::from_bytes(&seed)),
        None => err("not a base64 Ed25519 key seed"),
    }
}

/// A private key as the text of its key file: its 32-byte seed in base64.
pub fn signing_key_text(seed: &[u8; 32]) -> String {
    STANDARD.encode(seed)
}

/// A public key, as its 32 bytes in base64.
pub fn verifying_key(text: &str) -> Result<VerifyingKey> {
    let bytes = match STANDARD.decode(text.trim()).ok().and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()) {
        Some(bytes) => bytes,
        None => return err("not a base64 Ed25519 public key"),
    };
    VerifyingKey::from_bytes(&bytes).map_err(|_| Error("not an Ed25519 public key".into()))
}

pub fn public_key_text(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().to_bytes())
}

/// The signature of a manifest, as its 64 bytes in base64.
pub fn sign(key: &SigningKey, manifest: &[u8]) -> String {
    STANDARD.encode(key.sign(manifest).to_bytes())
}

/// A signature's 64 bytes, from its base64 text.
pub fn signature_bytes(text: &str) -> Result<[u8; 64]> {
    let bytes = STANDARD.decode(text.trim()).ok().and_then(|bytes| <[u8; 64]>::try_from(bytes).ok());
    bytes.ok_or_else(|| Error("not a base64 Ed25519 signature".into()))
}

/// Which of the trusted keys signed the manifest: its index in `trusted`.
pub fn signer(manifest: &[u8], signature_text: &str, trusted: &[VerifyingKey]) -> Result<usize> {
    let bad = || Error("bad signature".into());
    let bytes = STANDARD.decode(signature_text.trim()).map_err(|_| bad())?;
    let signature = Signature::from_slice(&bytes).map_err(|_| bad())?;
    trusted.iter().position(|key| key.verify_strict(manifest, &signature).is_ok()).ok_or_else(bad)
}

/// [`TRUSTED`] as keys.
pub fn trusted() -> Vec<VerifyingKey> {
    TRUSTED.iter().filter_map(|text| verifying_key(text).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trusted_key_parses() {
        for text in TRUSTED {
            assert!(verifying_key(text).is_ok(), "{text} is not a public key");
        }
        assert_eq!(trusted().len(), TRUSTED.len());
    }

    #[test]
    fn a_signature_by_a_weak_key_is_refused() {
        // The identity point as the key, and as R with s = 0: a signature
        // that plain verification accepts for every message.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        let key = VerifyingKey::from_bytes(&identity).unwrap();
        let mut signature = [0u8; 64];
        signature[0] = 1;
        let text = STANDARD.encode(signature);
        assert!(signer(b"any manifest", &text, &[key]).is_err());
    }
}
