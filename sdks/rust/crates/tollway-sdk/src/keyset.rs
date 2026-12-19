//! Key-set documents: published verification keys for signed receipts.
//!
//! JWK Set documents (RFC 7517) carry Ed25519 (`OKP`) and P-256 (`EC`) keys
//! with their status. The legacy `{ "keys": [{ keyId, algorithm, publicKey }] }`
//! and key-id-map forms remain accepted.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::VerifyingKey;
use p256::ecdsa::VerifyingKey as P256VerifyingKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::str::FromStr;

use crate::{Error, Result};

pub const EDDSA_ALGORITHM: &str = "EdDSA";
pub const ED25519_ALGORITHM: &str = "Ed25519";
pub const ES256_ALGORITHM: &str = "ES256";

/// Folds the two Ed25519 spellings into the JOSE name.
pub fn canonical_algorithm(name: &str) -> &str {
    if name == ED25519_ALGORITHM {
        EDDSA_ALGORITHM
    } else {
        name
    }
}

/// One published verification key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySetEntry {
    pub key_id: String,
    pub algorithm: String,
    pub public_key: String,
}

#[derive(Debug, Clone)]
pub enum KeyStatus {
    Active,
    Retired { retired_at: String },
    Revoked { revoked_at: Option<String> },
}

#[derive(Debug, Clone)]
pub enum KeyMaterial {
    Ed25519(VerifyingKey),
    P256(P256VerifyingKey),
}

#[derive(Debug, Clone)]
pub struct KeyRecord {
    pub key_id: String,
    pub algorithm: String,
    pub status: KeyStatus,
    pub material: KeyMaterial,
}

/// A parsed key set. Entries keep their algorithm and status for verification.
#[derive(Debug, Clone, Default)]
pub struct KeySet {
    keys: BTreeMap<String, KeyRecord>,
    issued_at: Option<String>,
    expires_at: Option<String>,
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

    pub fn insert(&mut self, key_id: impl Into<String>, key: VerifyingKey) {
        let key_id = key_id.into();
        self.keys.insert(
            key_id.clone(),
            KeyRecord {
                key_id,
                algorithm: EDDSA_ALGORITHM.into(),
                status: KeyStatus::Active,
                material: KeyMaterial::Ed25519(key),
            },
        );
    }

    pub fn insert_ed25519(
        &mut self,
        key_id: impl Into<String>,
        key: VerifyingKey,
        algorithm: impl Into<String>,
        status: KeyStatus,
    ) {
        let key_id = key_id.into();
        self.keys.insert(
            key_id.clone(),
            KeyRecord {
                key_id,
                algorithm: canonical_algorithm(&algorithm.into()).to_string(),
                status,
                material: KeyMaterial::Ed25519(key),
            },
        );
    }

    pub fn insert_p256(
        &mut self,
        key_id: impl Into<String>,
        key: P256VerifyingKey,
        status: KeyStatus,
    ) {
        let key_id = key_id.into();
        self.keys.insert(
            key_id.clone(),
            KeyRecord {
                key_id,
                algorithm: ES256_ALGORITHM.into(),
                status,
                material: KeyMaterial::P256(key),
            },
        );
    }

    /// Legacy accessor for an Ed25519 key, kept for callers that hold a set of
    /// Ed25519 keys directly.
    pub fn get(&self, key_id: &str) -> Option<&VerifyingKey> {
        match self.keys.get(key_id).map(|record| &record.material) {
            Some(KeyMaterial::Ed25519(key)) => Some(key),
            _ => None,
        }
    }

    pub fn get_record(&self, key_id: &str) -> Option<&KeyRecord> {
        self.keys.get(key_id)
    }

    pub fn expires_at(&self) -> Option<&str> {
        self.expires_at.as_deref()
    }

    pub fn issued_at(&self) -> Option<&str> {
        self.issued_at.as_deref()
    }

    /// Parses JWK Set, legacy document, or legacy id-to-key map forms.
    pub fn parse(value: &Value) -> Result<Self> {
        let Some(object) = value.as_object() else {
            return Err(Error::InvalidHeader(
                "key set is neither a {\"keys\": [...]} document nor a key-id map".into(),
            ));
        };

        let mut set = Self::new();
        if let Some(keys) = object.get("keys") {
            let entries = keys.as_array().ok_or_else(|| {
                Error::InvalidHeader("key set keys must be an array".into())
            })?;
            let is_jwk = entries.iter().any(|entry| {
                entry
                    .as_object()
                    .is_some_and(|object| object.contains_key("kty"))
            });
            if is_jwk {
                set.parse_jwk_document(object, entries)?;
            } else {
                for key in object.keys() {
                    if key != "keys" {
                        return Err(Error::InvalidHeader(format!(
                            "key set has unrecognized field {key}"
                        )));
                    }
                }
                for entry in entries {
                    let parsed: KeySetEntry =
                        serde_json::from_value(entry.clone()).map_err(|e| {
                            Error::InvalidHeader(format!("key-set entry: {e}"))
                        })?;
                    if canonical_algorithm(&parsed.algorithm) != EDDSA_ALGORITHM {
                        return Err(Error::InvalidHeader(format!(
                            "key-set algorithm {} is not Ed25519",
                            parsed.algorithm
                        )));
                    }
                    if parsed.key_id.is_empty() {
                        return Err(Error::InvalidHeader(
                            "key-set entry has no keyId".into(),
                        ));
                    }
                    if set.keys.contains_key(&parsed.key_id) {
                        return Err(Error::InvalidHeader(format!(
                            "duplicate kid {}",
                            parsed.key_id
                        )));
                    }
                    set.insert_ed25519(
                        parsed.key_id,
                        parse_ed25519_key(&parsed.public_key)?,
                        parsed.algorithm,
                        KeyStatus::Active,
                    );
                }
            }
            return Ok(set);
        }

        for (key_id, raw) in object {
            let text = raw.as_str().ok_or_else(|| {
                Error::InvalidHeader(format!("key {key_id} is not a string"))
            })?;
            set.insert(key_id.clone(), parse_ed25519_key(text)?);
        }
        Ok(set)
    }

    fn parse_jwk_document(
        &mut self,
        object: &serde_json::Map<String, Value>,
        entries: &[Value],
    ) -> Result<()> {
        for field in object.keys() {
            if !matches!(field.as_str(), "keys" | "issuedAt" | "expiresAt") {
                return Err(Error::InvalidHeader(format!(
                    "key set has unrecognized field {field}"
                )));
            }
        }
        if let Some(value) = object.get("issuedAt") {
            let text = value.as_str().ok_or_else(|| {
                Error::InvalidHeader("key set issuedAt must be a string".into())
            })?;
            parse_timestamp(text)?;
            self.issued_at = Some(text.to_string());
        }
        if let Some(value) = object.get("expiresAt") {
            let text = value.as_str().ok_or_else(|| {
                Error::InvalidHeader("key set expiresAt must be a string".into())
            })?;
            parse_timestamp(text)?;
            self.expires_at = Some(text.to_string());
        }

        for entry in entries {
            let object = entry.as_object().ok_or_else(|| {
                Error::InvalidHeader("key-set entry is not an object".into())
            })?;
            let kty = required_str(object, "kty")?;
            let kid = required_str(object, "kid")?;
            let alg = required_str(object, "alg")?;
            let status = parse_status(object.get("status"))?;
            if self.keys.contains_key(kid) {
                return Err(Error::InvalidHeader(format!("duplicate kid {kid}")));
            }
            match (kty, alg) {
                ("OKP", "EdDSA") => {
                    allow_fields(object, &["kty", "crv", "x", "kid", "alg", "use", "status"])?;
                    if required_str(object, "crv")? != "Ed25519" {
                        return Err(Error::InvalidHeader(format!(
                            "key {kid} is not an Ed25519 key"
                        )));
                    }
                    if let Some(use_) = object.get("use") {
                        if use_.as_str() != Some("sig") {
                            return Err(Error::InvalidHeader(format!(
                                "key {kid} use must be sig"
                            )));
                        }
                    }
                    let x = decode_jwk_parameter(required_str(object, "x")?, 32, kid)?;
                    let key = VerifyingKey::from_bytes(&x).map_err(|e| {
                        Error::InvalidHeader(format!(
                            "public key is not a valid Ed25519 key: {e}"
                        ))
                    })?;
                    self.keys.insert(
                        kid.to_string(),
                        KeyRecord {
                            key_id: kid.to_string(),
                            algorithm: EDDSA_ALGORITHM.into(),
                            status,
                            material: KeyMaterial::Ed25519(key),
                        },
                    );
                }
                ("EC", "ES256") => {
                    allow_fields(
                        object,
                        &["kty", "crv", "x", "y", "kid", "alg", "use", "status"],
                    )?;
                    if required_str(object, "crv")? != "P-256" {
                        return Err(Error::InvalidHeader(format!(
                            "key {kid} is not a P-256 key"
                        )));
                    }
                    if let Some(use_) = object.get("use") {
                        if use_.as_str() != Some("sig") {
                            return Err(Error::InvalidHeader(format!(
                                "key {kid} use must be sig"
                            )));
                        }
                    }
                    let x = decode_jwk_parameter(required_str(object, "x")?, 32, kid)?;
                    let y = decode_jwk_parameter(required_str(object, "y")?, 32, kid)?;
                    let mut sec1 = [0u8; 65];
                    sec1[0] = 0x04;
                    sec1[1..33].copy_from_slice(&x);
                    sec1[33..].copy_from_slice(&y);
                    let key = P256VerifyingKey::from_sec1_bytes(&sec1).map_err(|e| {
                        Error::InvalidHeader(format!(
                            "key {kid} is not a valid P-256 public key: {e}"
                        ))
                    })?;
                    self.keys.insert(
                        kid.to_string(),
                        KeyRecord {
                            key_id: kid.to_string(),
                            algorithm: ES256_ALGORITHM.into(),
                            status,
                            material: KeyMaterial::P256(key),
                        },
                    );
                }
                _ => {
                    return Err(Error::InvalidHeader(format!(
                        "key {kid} has unsupported algorithm {alg}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Parses JSON text in any accepted form.
    pub fn parse_str(text: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(text)?;
        Self::parse(&value)
    }
}

fn required_str<'a>(object: &'a serde_json::Map<String, Value>, field: &str) -> Result<&'a str> {
    object
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::InvalidHeader(format!("key-set entry has no string {field}")))
}

fn allow_fields(object: &serde_json::Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(Error::InvalidHeader(format!(
                "key-set entry has unrecognized field {key}"
            )));
        }
    }
    Ok(())
}

fn parse_status(value: Option<&Value>) -> Result<KeyStatus> {
    let Some(value) = value else {
        return Ok(KeyStatus::Active);
    };
    let object = value
        .as_object()
        .ok_or_else(|| Error::InvalidHeader("key status must be an object".into()))?;
    let state = required_str(object, "state")?;
    match state {
        "active" => {
            allow_fields(object, &["state"])?;
            Ok(KeyStatus::Active)
        }
        "retired" => {
            allow_fields(object, &["state", "retiredAt"])?;
            let retired_at = required_str(object, "retiredAt")?.to_string();
            parse_timestamp(&retired_at)?;
            Ok(KeyStatus::Retired { retired_at })
        }
        "revoked" => {
            allow_fields(object, &["state", "revokedAt"])?;
            let revoked_at = match object.get("revokedAt") {
                Some(value) => {
                    let text = value.as_str().ok_or_else(|| {
                        Error::InvalidHeader("key revokedAt must be a string".into())
                    })?;
                    parse_timestamp(text)?;
                    Some(text.to_string())
                }
                None => None,
            };
            Ok(KeyStatus::Revoked { revoked_at })
        }
        other => Err(Error::InvalidHeader(format!(
            "key status state {other} is not active, retired or revoked"
        ))),
    }
}

fn parse_timestamp(text: &str) -> Result<jiff::Timestamp> {
    jiff::Timestamp::from_str(text)
        .map_err(|e| Error::InvalidHeader(format!("invalid ISO 8601 timestamp {text}: {e}")))
}

fn parse_ed25519_key(text: &str) -> Result<VerifyingKey> {
    let bytes = B64
        .decode(text.trim().trim_end_matches('='))
        .map_err(|e| Error::InvalidHeader(format!("public key is not base64url: {e}")))?;
    let array: [u8; 32] = bytes.clone().try_into().map_err(|_| {
        Error::InvalidHeader(format!(
            "public key is {} bytes, expected 32",
            bytes.len()
        ))
    })?;
    VerifyingKey::from_bytes(&array)
        .map_err(|e| Error::InvalidHeader(format!("public key is not a valid Ed25519 key: {e}")))
}

fn decode_jwk_parameter(text: &str, expected: usize, kid: &str) -> Result<Vec<u8>> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::InvalidHeader(format!(
            "key {kid} parameter is not base64url without padding"
        )));
    }
    let bytes = B64
        .decode(text)
        .map_err(|e| Error::InvalidHeader(format!("key {kid} parameter is not base64url: {e}")))?;
    if bytes.len() != expected {
        return Err(Error::InvalidHeader(format!(
            "key {kid} parameter is {} bytes, expected {expected}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{KeySet, ED25519_ALGORITHM};
    use serde_json::json;

    #[test]
    fn parses_map_form() {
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

    #[test]
    fn parses_jwk_set_and_status() {
        let set = KeySet::parse(&json!({
            "keys": [{
                "kty": "OKP",
                "crv": "Ed25519",
                "x": "PUAXw-hDiVqStwqnTRt-vJyYLM8uxJaMwM1V8Sr0Zgw",
                "kid": "rfc8032-test2",
                "alg": "EdDSA",
                "use": "sig",
                "status": {"state": "active"}
            }]
        }))
        .unwrap();
        assert_eq!(set.len(), 1);
        assert_eq!(set.get_record("rfc8032-test2").unwrap().algorithm, "EdDSA");
    }

    #[test]
    fn allows_eddsa_in_legacy_entries() {
        let set = KeySet::parse(&json!({
            "keys": [{"keyId": "k2", "algorithm": ED25519_ALGORITHM, "publicKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}]
        }))
        .unwrap();
        assert!(set.get("k2").is_some());
    }
}
