//! Signed receipt parse and Ed25519 verification.
//!
//! Wire shape: `{ "receipt": body, "signature": { "algorithm", "keyId", "value" } }`.
//! The signature covers the canonical JSON of `body` (see [`crate::canonical`]).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::canonical::canonical_json;
use crate::keyset::KeySet;
use crate::{parse_amount, Error, Result};

/// Signature block attached to a receipt body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptSignature {
    pub algorithm: String,
    pub key_id: String,
    /// base64url (unpadded) Ed25519 signature.
    pub value: String,
}

/// A signed receipt: body plus signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedReceipt {
    pub receipt: Value,
    pub signature: ReceiptSignature,
}

/// Why a receipt failed verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyFailure {
    pub key_id: Option<String>,
    pub reason: String,
}

/// Parses a signed receipt from JSON text (file or stdin).
pub fn parse_signed_receipt(text: &str) -> Result<SignedReceipt> {
    let value: Value = serde_json::from_str(text)?;
    parse_signed_receipt_value(&value)
}

/// Parses a signed receipt from an already-decoded JSON value or a
/// base64 `TOLLWAY-RECEIPT` header payload.
pub fn parse_signed_receipt_value(value: &Value) -> Result<SignedReceipt> {
    if value.get("receipt").is_some() && value.get("signature").is_some() {
        let receipt = value
            .get("receipt")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::CorruptReceipt("receipt body is not an object".into()))?;
        for field in [
            "id", "issuedAt", "payee", "asset", "model", "resource", "network", "payer", "amount",
        ] {
            let text = receipt
                .get(field)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    Error::CorruptReceipt(format!("receipt body has no string field {field}"))
                })?;
            if field == "amount" {
                parse_amount(text)?;
            }
        }
        let signature: ReceiptSignature =
            serde_json::from_value(value.get("signature").cloned().unwrap_or(Value::Null))
                .map_err(|e| Error::CorruptReceipt(format!("signature: {e}")))?;
        return Ok(SignedReceipt {
            receipt: value.get("receipt").cloned().unwrap_or(Value::Null),
            signature,
        });
    }
    Err(Error::CorruptReceipt(
        "value is not a signed receipt ({receipt, signature})".into(),
    ))
}

/// Decodes a `TOLLWAY-RECEIPT` header value into a signed receipt.
pub fn decode_receipt_header(header: &str) -> Result<SignedReceipt> {
    let bytes = B64.decode(header.trim().trim_end_matches('='))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    parse_signed_receipt_value(&value)
}

/// Verifies `receipt` against `keys`. Only Ed25519 is accepted.
pub fn verify_signed_receipt(
    receipt: &SignedReceipt,
    keys: &KeySet,
) -> std::result::Result<(), VerifyFailure> {
    if receipt.signature.algorithm != "Ed25519" {
        return Err(VerifyFailure {
            key_id: Some(receipt.signature.key_id.clone()),
            reason: format!(
                "signature algorithm {} is not Ed25519",
                receipt.signature.algorithm
            ),
        });
    }
    let Some(key) = keys.get(&receipt.signature.key_id) else {
        return Err(VerifyFailure {
            key_id: Some(receipt.signature.key_id.clone()),
            reason: "signature does not verify against any trusted key".into(),
        });
    };
    let sig_bytes = B64
        .decode(receipt.signature.value.trim().trim_end_matches('='))
        .map_err(|_| VerifyFailure {
            key_id: Some(receipt.signature.key_id.clone()),
            reason: "signature.value is not base64url".into(),
        })?;
    let sig_array: [u8; 64] = sig_bytes.try_into().map_err(|_| VerifyFailure {
        key_id: Some(receipt.signature.key_id.clone()),
        reason: "signature.value is not 64 bytes".into(),
    })?;
    let signature = Signature::from_bytes(&sig_array);
    let message = canonical_json(&receipt.receipt).into_bytes();
    // Strict verification also rejects weak public keys and non-canonical
    // signatures, which plain `verify` accepts.
    key.verify_strict(&message, &signature)
        .map_err(|_| VerifyFailure {
            key_id: Some(receipt.signature.key_id.clone()),
            reason: "signature does not verify against any trusted key".into(),
        })
}

/// Signs a receipt body with `signer`, producing a signed receipt.
pub fn sign_receipt_body(signer: &VerifyingKeyPair, body: &Value) -> Result<SignedReceipt> {
    let message = canonical_json(body).into_bytes();
    let signature = signer.sign(&message);
    Ok(SignedReceipt {
        receipt: body.clone(),
        signature: ReceiptSignature {
            algorithm: "Ed25519".into(),
            key_id: signer.key_id.clone(),
            value: B64.encode(signature),
        },
    })
}

/// Ed25519 signing key plus the key id published in the key set.
pub struct VerifyingKeyPair {
    pub key_id: String,
    key: ed25519_dalek::SigningKey,
}

impl VerifyingKeyPair {
    pub fn new(key_id: impl Into<String>, seed: [u8; 32]) -> Self {
        Self {
            key_id: key_id.into(),
            key: ed25519_dalek::SigningKey::from_bytes(&seed),
        }
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        use ed25519_dalek::Signer;
        self.key.sign(message).to_bytes()
    }
}

/// Collects verify results for a receipt log (JSON array of signed receipts).
pub fn verify_receipt_log(
    text: &str,
    keys: &KeySet,
) -> Result<Vec<std::result::Result<(), VerifyFailure>>> {
    let value: Value = serde_json::from_str(text)?;
    let items = value
        .as_array()
        .ok_or_else(|| Error::CorruptReceipt("receipt log is not a JSON array".into()))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match parse_signed_receipt_value(item) {
            Ok(receipt) => out.push(verify_signed_receipt(&receipt, keys)),
            Err(e) => out.push(Err(VerifyFailure {
                key_id: None,
                reason: e.to_string(),
            })),
        }
    }
    Ok(out)
}

/// Summary object for CLI JSON output.
pub fn verify_report(ok: bool, key_id: Option<&str>, reason: Option<&str>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("valid".into(), json!(ok));
    if let Some(id) = key_id {
        map.insert("keyId".into(), json!(id));
    }
    if let Some(reason) = reason {
        map.insert("reason".into(), json!(reason));
    }
    Value::Object(map)
}

/// Builds an unsigned receipt body (#433).
///
/// `fields` holds the v1 body fields (`id`, `payer`, `payee`, `amount`, `asset`,
/// `resource`, `model`, `settlement`, `network`, `issuedAt`, and optional
/// `expiresAt`). A body with both `offer_hash` and `method` is version 2; a body
/// with neither is version 1; supplying only one is an error, so a v2 field is
/// never dropped silently (`docs/receipt-format.md`).
pub fn build_receipt(
    fields: &serde_json::Map<String, Value>,
    offer_hash: Option<&str>,
    method: Option<&str>,
) -> Result<Value> {
    let mut body = fields.clone();
    match (offer_hash, method) {
        (None, None) => {
            body.insert("version".into(), json!(1));
        }
        (Some(hash), Some(method)) => {
            if method != method.to_ascii_uppercase() {
                return Err(Error::CorruptReceipt("method must be uppercase".into()));
            }
            body.insert("version".into(), json!(2));
            body.insert("offerHash".into(), json!(hash));
            body.insert("method".into(), json!(method));
        }
        _ => {
            return Err(Error::CorruptReceipt(
                "offerHash and method must be given together (invalid-receipt)".into(),
            ))
        }
    }
    Ok(Value::Object(body))
}
