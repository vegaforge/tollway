//! Key-set documents: published verification keys for signed receipts.
//!
//! Two shapes are accepted, matching `packages/cli/src/verify.ts`:
//! - a document `{ "keys": [ { "keyId", "algorithm", "publicKey" } ] }`
//! - a map of key id to base64url Ed25519 public key

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{VerifyingKey, VerifyingKey as PublicKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::{Error, Result};

/// One published verification key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySetEntry {
    pub key_id: String,
    /// Currently only `Ed25519` is verified.
    pub algorithm: String,
    /// base64url (unpadded) 32-byte Ed25519 public key.
    pub public_key: String,
}

/// A parsed key set: key id to verifying key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeySet {
    keys: BTreeMap<String, PublicKey>,
}

impl KeySet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn insert(&mut self, key_id: impl Into<String>, key: PublicKey) {
        self.keys.insert(key_id.into(), key);
    }

    pub fn get(&self, key_id: &str) -> Option<&PublicKey> {
        self.keys.get(key_id)
    }

    /// Parses either the document form or the id-to-key map form.
    pub fn parse(value: &Value) -> Result<Self> {
        let mut set = Self::new();
        if let Some(keys) = value.get("keys").and_then(Value::as_array) {
            for entry in keys {
                let parsed: KeySetEntry = serde_json::from_value(entry.clone())
                    .map_err(|e| Error::InvalidHeader(format!("key-set entry: {e}")))?;
                if parsed.algorithm != "Ed25519" {
                    return Err(Error::InvalidHeader(format!(
                        "key-set algorithm {} is not Ed25519",
                        parsed.algorithm
                    )));
                }
                set.insert(parsed.key_id, parse_public_key(&parsed.public_key)?);
            }
            return Ok(set);
        }
        if value.is_object() && !value.is_null() {
            let map = value.as_object().expect("object");
            for (key_id, raw) in map {
                let text = raw
                    .as_str()
                    .ok_or_else(|| Error::InvalidHeader(format!("key {key_id} is not a string")))?;
                set.insert(key_id.clone(), parse_public_key(text)?);
            }
            return Ok(set);
        }
        Err(Error::InvalidHeader(
            "key set is neither a {\"keys\": [...]} document nor a key-id map".into(),
        ))
    }

    /// Parses JSON text in either accepted form.
    pub fn parse_str(text: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(text)?;
        Self::parse(&value)
    }
}

fn parse_public_key(text: &str) -> Result<PublicKey> {
    let bytes = B64
        .decode(text.trim().trim_end_matches('='))
        .map_err(|e| Error::InvalidHeader(format!("public key is not base64url: {e}")))?;
    let array: [u8; 32] = bytes.try_into().map_err(|bytes: Vec<u8>| {
        Error::InvalidHeader(format!("public key is {} bytes, expected 32", bytes.len()))
    })?;
    VerifyingKey::from_bytes(&array)
        .map_err(|e| Error::InvalidHeader(format!("public key is not a valid Ed25519 key: {e}")))
}

#[cfg(test)]
mod tests {
    use super::KeySet;
    use serde_json::json;

    #[test]
    fn parses_map_form() {
        // 32 zero bytes, base64url.
        let set =
            KeySet::parse(&json!({"k1": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"})).unwrap();
        assert_eq!(set.len(), 1);
        assert!(set.get("k1").is_some());
    }

    #[test]
    fn parses_document_form() {
        let set = KeySet::parse(&json!({
            "keys": [{"keyId": "k2", "algorithm": "Ed25519", "publicKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}]
        }))
        .unwrap();
        assert!(set.get("k2").is_some());
    }

    #[test]
    fn rejects_unknown_algorithm() {
        let err = KeySet::parse(&json!({
            "keys": [{"keyId": "k", "algorithm": "RSA", "publicKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}]
        }));
        assert!(err.is_err());
    }
}
