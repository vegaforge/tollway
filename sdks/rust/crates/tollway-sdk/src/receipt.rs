//! Signed receipt parse, strict validation, signing and verification.
//!
//! Wire shape: `{ "receipt": body, "signature": { "algorithm", "keyId", "value" } }`.
//! The signature covers the canonical JSON of `body` (see [`crate::canonical`]).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{Signature, Signer as _, VerifyingKey};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature as P256Signature, SigningKey as P256SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::canonical::canonical_json;
use crate::keyset::{
    canonical_algorithm, KeyMaterial, KeySet, KeyStatus, EDDSA_ALGORITHM, ES256_ALGORITHM,
};
use crate::{parse_amount, Error, Result};

const MAX_SAFE_INTEGER: u64 = (1u64 << 53) - 1;

/// Signature block attached to a receipt body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiptSignature {
    pub algorithm: String,
    pub key_id: String,
    pub value: String,
}

/// A signed receipt: body plus signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReceipt {
    pub receipt: Value,
    pub signature: ReceiptSignature,
}

/// The kind of verification failure. `reason` carries the human-readable
/// detail for callers that display it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyFailureKind {
    Schema,
    UnsupportedAlgorithm,
    UnknownKey,
    AlgorithmMismatch,
    RetiredKey,
    RevokedKey,
    KeySetExpired,
    InvalidSignatureEncoding,
    SignatureMismatch,
    ReceiptExpired,
    VerifierFailed,
}

/// Why a receipt failed verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyFailure {
    pub kind: VerifyFailureKind,
    pub key_id: Option<String>,
    pub reason: String,
}

impl fmt::Display for VerifyFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for VerifyFailure {}

fn failure(
    kind: VerifyFailureKind,
    key_id: Option<&str>,
    reason: impl Into<String>,
) -> VerifyFailure {
    VerifyFailure {
        kind,
        key_id: key_id.map(str::to_owned),
        reason: reason.into(),
    }
}

/// An asynchronous signer: in-process by default, or a remote KMS/HSM.
///
/// `sign_blocking` exists for synchronous callers such as the receipt log.
/// The built-in signers implement it; remote signers can implement it when
/// they have a blocking bridge, or use [`sign_receipt_with`] asynchronously.
pub trait ReceiptSigner: Send + Sync {
    fn key_id(&self) -> &str;
    fn algorithm(&self) -> &str;
    fn sign<'a>(
        &'a self,
        message: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>>> + Send + 'a>>;

    fn sign_blocking(&self, message: &[u8]) -> Result<Vec<u8>> {
        let _ = message;
        Err(Error::Unsupported(
            "signer does not support synchronous signing".into(),
        ))
    }
}

/// Parses a signed receipt from JSON text (file or stdin).
pub fn parse_signed_receipt(text: &str) -> Result<SignedReceipt> {
    let value: Value = serde_json::from_str(text)?;
    parse_signed_receipt_value(&value)
}

/// Parses and strictly validates a signed receipt from an already-decoded JSON value.
pub fn parse_signed_receipt_value(value: &Value) -> Result<SignedReceipt> {
    validate_signed_receipt_value(value).map_err(Error::CorruptReceipt)?;
    let signature: ReceiptSignature =
        serde_json::from_value(value.get("signature").cloned().unwrap_or(Value::Null))
            .map_err(|e| Error::CorruptReceipt(format!("signature: {e}")))?;
    Ok(SignedReceipt {
        receipt: value.get("receipt").cloned().unwrap_or(Value::Null),
        signature,
    })
}

/// Decodes a `TOLLWAY-RECEIPT` header value into a signed receipt.
pub fn decode_receipt_header(header: &str) -> Result<SignedReceipt> {
    let bytes = B64.decode(header.trim().trim_end_matches('='))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    parse_signed_receipt_value(&value)
}

/// Validates the signed-receipt envelope and the strict receipt body.
/// Returns the first issue with its JSON path, matching the published reason
/// shape (`receipt.version: ...`).
pub fn validate_signed_receipt_value(value: &Value) -> std::result::Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| "(root): expected object".to_string())?;
    for key in object.keys() {
        if key != "receipt" && key != "signature" {
            return Err(format!("(root): unrecognized key {key}"));
        }
    }
    let body = object
        .get("receipt")
        .ok_or_else(|| "receipt: expected object".to_string())?;
    validate_receipt_body(body).map_err(|issue| format!("receipt.{issue}"))?;
    let signature = object
        .get("signature")
        .and_then(Value::as_object)
        .ok_or_else(|| "signature: expected object".to_string())?;
    for key in signature.keys() {
        if !matches!(key.as_str(), "keyId" | "algorithm" | "value") {
            return Err(format!("signature: unrecognized key {key}"));
        }
    }
    for field in ["keyId", "algorithm", "value"] {
        if signature
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(|text| text.is_empty())
        {
            return Err(format!("signature.{field}: expected non-empty string"));
        }
    }
    Ok(())
}

/// Validates a receipt body, rejecting unknown fields, versions and settlement
/// kinds and enforcing model/settlement coherence.
pub fn validate_receipt_body(body: &Value) -> std::result::Result<(), String> {
    let object = body
        .as_object()
        .ok_or_else(|| "expected object".to_string())?;
    let version = match object.get("version") {
        Some(Value::Number(number)) if number.as_u64() == Some(1) => 1,
        Some(Value::Number(number)) if number.as_u64() == Some(2) => 2,
        Some(_) => return Err("version: Invalid discriminator value. Expected '1' | '2'".into()),
        None => return Err("version: Invalid discriminator value. Expected '1' | '2'".into()),
    };
    let allowed: &[&str] = if version == 2 {
        &[
            "version",
            "id",
            "payer",
            "payee",
            "amount",
            "asset",
            "resource",
            "model",
            "settlement",
            "network",
            "issuedAt",
            "offerHash",
            "method",
            "expiresAt",
        ]
    } else {
        &[
            "version",
            "id",
            "payer",
            "payee",
            "amount",
            "asset",
            "resource",
            "model",
            "settlement",
            "network",
            "issuedAt",
        ]
    };
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{key}: unrecognized key"));
        }
    }
    for field in [
        "id",
        "payer",
        "payee",
        "amount",
        "asset",
        "resource",
        "model",
        "settlement",
        "network",
        "issuedAt",
    ] {
        if !object.contains_key(field) {
            return Err(format!("{field}: expected value"));
        }
    }
    for field in ["id", "payer", "payee", "asset", "resource"] {
        if object
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(|text| text.is_empty())
        {
            return Err(format!("{field}: expected non-empty string"));
        }
    }
    let amount = object
        .get("amount")
        .and_then(Value::as_str)
        .ok_or_else(|| "amount: expected string".to_string())?;
    if !amount.bytes().all(|b| b.is_ascii_digit()) || amount.is_empty() {
        return Err("amount: amount must be an integer string".into());
    }
    parse_amount(amount).map_err(|_| "amount: amount must be an integer string".to_string())?;

    let model = object
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| matches!(*model, "x402" | "mpp-charge" | "mpp-channel"))
        .ok_or_else(|| "model: expected x402, mpp-charge or mpp-channel".to_string())?;
    let network = object
        .get("network")
        .and_then(Value::as_str)
        .filter(|network| matches!(*network, "testnet" | "mainnet"))
        .ok_or_else(|| "network: expected testnet or mainnet".to_string())?;
    let _ = network;

    let issued_at_text = object
        .get("issuedAt")
        .and_then(Value::as_str)
        .ok_or_else(|| "issuedAt: expected string".to_string())?;
    let issued_at = parse_timestamp(issued_at_text)
        .map_err(|_| "issuedAt: invalid ISO 8601 timestamp".to_string())?;

    validate_settlement(object.get("settlement"), model)?;

    if version == 2 {
        for field in ["offerHash", "method"] {
            if object
                .get(field)
                .and_then(Value::as_str)
                .is_none_or(|text| text.is_empty())
            {
                return Err(format!("{field}: expected non-empty string"));
            }
        }
        if let Some(expires_at) = object.get("expiresAt") {
            let text = expires_at
                .as_str()
                .ok_or_else(|| "expiresAt: expected string".to_string())?;
            let expires = parse_timestamp(text)
                .map_err(|_| "expiresAt: invalid ISO 8601 timestamp".to_string())?;
            if expires <= issued_at {
                return Err("expiresAt: expiresAt must be strictly after issuedAt".into());
            }
        }
    }
    Ok(())
}

fn validate_settlement(settlement: Option<&Value>, model: &str) -> std::result::Result<(), String> {
    let object = settlement
        .and_then(Value::as_object)
        .ok_or_else(|| "settlement: expected object".to_string())?;
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "settlement.kind: expected transaction or channel-commitment".to_string())?;
    match kind {
        "transaction" => {
            for key in object.keys() {
                if !matches!(key.as_str(), "kind" | "txHash") {
                    return Err(format!("settlement.{key}: unrecognized key"));
                }
            }
            if object
                .get("txHash")
                .and_then(Value::as_str)
                .is_none_or(|text| text.is_empty())
            {
                return Err("settlement.txHash: expected non-empty string".into());
            }
        }
        "channel-commitment" => {
            for key in object.keys() {
                if !matches!(key.as_str(), "kind" | "channelId" | "sequence") {
                    return Err(format!("settlement.{key}: unrecognized key"));
                }
            }
            if object
                .get("channelId")
                .and_then(Value::as_str)
                .is_none_or(|text| text.is_empty())
            {
                return Err("settlement.channelId: expected non-empty string".into());
            }
            let sequence = object
                .get("sequence")
                .and_then(Value::as_u64)
                .filter(|value| *value <= MAX_SAFE_INTEGER)
                .ok_or_else(|| {
                    "settlement.sequence: expected a non-negative integer".to_string()
                })?;
            let _ = sequence;
        }
        other => {
            return Err(format!(
                "settlement.kind: Invalid discriminator value. Expected 'transaction' | 'channel-commitment', got '{other}'"
            ))
        }
    }
    let expected = match model {
        "x402" | "mpp-charge" => "transaction",
        "mpp-channel" => "channel-commitment",
        _ => unreachable!(),
    };
    if kind != expected {
        return Err(format!(
            "settlement.kind: model \"{model}\" settles via \"{expected}\", got \"{kind}\""
        ));
    }
    Ok(())
}

fn parse_timestamp(text: &str) -> std::result::Result<jiff::Timestamp, ()> {
    if !(text.contains('T') && (text.ends_with('Z') || text.contains('+'))) {
        return Err(());
    }
    jiff::Timestamp::from_str(text).map_err(|_| ())
}

fn is_high_s(signature: &P256Signature) -> bool {
    use p256::elliptic_curve::scalar::IsHigh;
    bool::from(signature.s().is_high())
}

/// Verifies a signature over already-canonical message bytes with the key set.
pub fn verify_signature_with_keyset(
    message: &[u8],
    signature: &ReceiptSignature,
    keys: &KeySet,
    issued_at: Option<&jiff::Timestamp>,
    now: &jiff::Timestamp,
) -> std::result::Result<(), VerifyFailure> {
    let key_id = signature.key_id.as_str();
    if let Some(expires_at) = keys.expires_at() {
        if let Ok(expires) = jiff::Timestamp::from_str(expires_at) {
            if now >= &expires {
                return Err(failure(
                    VerifyFailureKind::KeySetExpired,
                    Some(key_id),
                    "key set has expired",
                ));
            }
        }
    }
    let algorithm = canonical_algorithm(&signature.algorithm);
    if algorithm != EDDSA_ALGORITHM && algorithm != ES256_ALGORITHM {
        return Err(failure(
            VerifyFailureKind::UnsupportedAlgorithm,
            Some(key_id),
            format!("algorithm {} is not supported", signature.algorithm),
        ));
    }
    let Some(record) = keys.get_record(key_id) else {
        return Err(failure(
            VerifyFailureKind::UnknownKey,
            Some(key_id),
            format!("unknown key {key_id}"),
        ));
    };
    if canonical_algorithm(&record.algorithm) != algorithm {
        return Err(failure(
            VerifyFailureKind::AlgorithmMismatch,
            Some(key_id),
            format!(
                "key {key_id} is bound to {}, not {}",
                record.algorithm, signature.algorithm
            ),
        ));
    }
    match &record.status {
        KeyStatus::Revoked { .. } => {
            return Err(failure(
                VerifyFailureKind::RevokedKey,
                Some(key_id),
                format!("key {key_id} is revoked"),
            ));
        }
        KeyStatus::Retired { retired_at } => {
            let Some(issued_at) = issued_at else {
                return Err(failure(
                    VerifyFailureKind::RetiredKey,
                    Some(key_id),
                    format!("key {key_id} is retired and issuedAt is unreadable"),
                ));
            };
            let retired = jiff::Timestamp::from_str(retired_at).map_err(|_| {
                failure(
                    VerifyFailureKind::RetiredKey,
                    Some(key_id),
                    format!("key {key_id} is retired and retiredAt is unreadable"),
                )
            })?;
            if issued_at >= &retired {
                return Err(failure(
                    VerifyFailureKind::RetiredKey,
                    Some(key_id),
                    format!(
                        "key {key_id} was retired at {retired_at}, before this receipt was issued"
                    ),
                ));
            }
        }
        KeyStatus::Active => {}
    }
    let bytes = B64.decode(&signature.value).map_err(|_| {
        failure(
            VerifyFailureKind::InvalidSignatureEncoding,
            Some(key_id),
            "signature.value is not base64url",
        )
    })?;
    if bytes.len() != 64 {
        return Err(failure(
            VerifyFailureKind::InvalidSignatureEncoding,
            Some(key_id),
            "signature.value is not 64 bytes",
        ));
    }
    match (&record.material, algorithm) {
        (KeyMaterial::Ed25519(key), EDDSA_ALGORITHM) => {
            let array: [u8; 64] = bytes.as_slice().try_into().map_err(|_| {
                failure(
                    VerifyFailureKind::InvalidSignatureEncoding,
                    Some(key_id),
                    "signature.value is not 64 bytes",
                )
            })?;
            let parsed = Signature::from_bytes(&array);
            key.verify_strict(message, &parsed).map_err(|_| {
                failure(
                    VerifyFailureKind::SignatureMismatch,
                    Some(key_id),
                    "signature does not verify against any trusted key",
                )
            })
        }
        (KeyMaterial::P256(key), ES256_ALGORITHM) => {
            let parsed = P256Signature::from_slice(&bytes).map_err(|_| {
                failure(
                    VerifyFailureKind::InvalidSignatureEncoding,
                    Some(key_id),
                    "signature.value is not 64 bytes",
                )
            })?;
            if is_high_s(&parsed) {
                return Err(failure(
                    VerifyFailureKind::SignatureMismatch,
                    Some(key_id),
                    "signature does not verify against any trusted key",
                ));
            }
            key.verify(message, &parsed).map_err(|_| {
                failure(
                    VerifyFailureKind::SignatureMismatch,
                    Some(key_id),
                    "signature does not verify against any trusted key",
                )
            })
        }
        _ => Err(failure(
            VerifyFailureKind::AlgorithmMismatch,
            Some(key_id),
            format!("key {key_id} is not bound to this algorithm"),
        )),
    }
}

/// Verifies `receipt` against `keys` at the current time.
pub fn verify_signed_receipt(
    receipt: &SignedReceipt,
    keys: &KeySet,
) -> std::result::Result<(), VerifyFailure> {
    let now = jiff::Timestamp::now();
    verify_signed_receipt_at(receipt, keys, Some(&now))
}

/// Verifies `receipt` against `keys`, using `now` for key expiry and a v2
/// receipt's `expiresAt`. The signature is checked before expiry, so
/// `"receipt expired"` is only reported for a signed receipt.
pub fn verify_signed_receipt_at(
    receipt: &SignedReceipt,
    keys: &KeySet,
    now: Option<&jiff::Timestamp>,
) -> std::result::Result<(), VerifyFailure> {
    let value = serde_json::to_value(receipt).map_err(|e| {
        failure(
            VerifyFailureKind::Schema,
            None,
            format!("receipt is not serialisable: {e}"),
        )
    })?;
    validate_signed_receipt_value(&value).map_err(|reason| {
        failure(
            VerifyFailureKind::Schema,
            Some(&receipt.signature.key_id),
            reason,
        )
    })?;
    let issued_at = receipt
        .receipt
        .get("issuedAt")
        .and_then(Value::as_str)
        .and_then(|text| jiff::Timestamp::from_str(text).ok());
    let current = now.copied().unwrap_or_else(jiff::Timestamp::now);
    verify_signature_with_keyset(
        canonical_json(&receipt.receipt).as_bytes(),
        &receipt.signature,
        keys,
        issued_at.as_ref(),
        &current,
    )?;
    if receipt.receipt.get("version").and_then(Value::as_u64) == Some(2) {
        if let Some(expires_at) = receipt.receipt.get("expiresAt").and_then(Value::as_str) {
            if let Ok(expires) = jiff::Timestamp::from_str(expires_at) {
                if current >= expires {
                    return Err(failure(
                        VerifyFailureKind::ReceiptExpired,
                        Some(&receipt.signature.key_id),
                        "receipt expired",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Signs and validates a receipt body with any signer, including a remote one.
pub async fn sign_receipt_with(body: &Value, signer: &dyn ReceiptSigner) -> Result<SignedReceipt> {
    validate_receipt_body(body).map_err(Error::CorruptReceipt)?;
    let message = canonical_json(body).into_bytes();
    let signature = signer.sign(&message).await?;
    Ok(SignedReceipt {
        receipt: body.clone(),
        signature: ReceiptSignature {
            algorithm: signer.algorithm().to_string(),
            key_id: signer.key_id().to_string(),
            value: B64.encode(signature),
        },
    })
}

/// Signs a receipt body with an in-process Ed25519 signer.
pub fn sign_receipt_body(signer: &VerifyingKeyPair, body: &Value) -> Result<SignedReceipt> {
    validate_receipt_body(body).map_err(Error::CorruptReceipt)?;
    let message = canonical_json(body).into_bytes();
    let signature = signer.sign_bytes(&message);
    Ok(SignedReceipt {
        receipt: body.clone(),
        signature: ReceiptSignature {
            algorithm: ED25519_SIGNATURE_ALGORITHM.into(),
            key_id: signer.key_id.clone(),
            value: B64.encode(signature),
        },
    })
}

const ED25519_SIGNATURE_ALGORITHM: &str = "Ed25519";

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

    pub fn sign_bytes(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

impl ReceiptSigner for VerifyingKeyPair {
    fn key_id(&self) -> &str {
        &self.key_id
    }

    fn algorithm(&self) -> &str {
        ED25519_SIGNATURE_ALGORITHM
    }

    fn sign<'a>(
        &'a self,
        message: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(async move { Ok(self.sign_bytes(message).to_vec()) })
    }

    fn sign_blocking(&self, message: &[u8]) -> Result<Vec<u8>> {
        Ok(self.sign_bytes(message).to_vec())
    }
}

/// In-process ES256 signer over a P-256 private scalar.
pub struct EcdsaP256Signer {
    pub key_id: String,
    key: P256SigningKey,
}

impl EcdsaP256Signer {
    pub fn new(key_id: impl Into<String>, secret: &[u8; 32]) -> Result<Self> {
        let key = P256SigningKey::from_slice(secret)
            .map_err(|_| Error::InvalidSigningKey("not a valid P-256 private key".into()))?;
        Ok(Self {
            key_id: key_id.into(),
            key,
        })
    }

    pub fn verifying_key(&self) -> p256::ecdsa::VerifyingKey {
        *self.key.verifying_key()
    }

    /// Signs with IEEE P1363 `r || s` and normalises `s` into the low half.
    pub fn sign_bytes(&self, message: &[u8]) -> Result<[u8; 64]> {
        let signature: P256Signature = self.key.sign(message);
        let signature = signature.normalize_s();
        let mut out = [0u8; 64];
        out.copy_from_slice(signature.to_bytes().as_slice());
        Ok(out)
    }

    pub fn public_jwk(&self) -> Value {
        let point = self.verifying_key().to_sec1_point(false);
        let x = point.x().map(|value| B64.encode(value)).unwrap_or_default();
        let y = point.y().map(|value| B64.encode(value)).unwrap_or_default();
        json!({
            "kty": "EC",
            "crv": "P-256",
            "x": x,
            "y": y,
            "kid": self.key_id,
            "alg": ES256_ALGORITHM,
            "use": "sig"
        })
    }
}

impl ReceiptSigner for EcdsaP256Signer {
    fn key_id(&self) -> &str {
        &self.key_id
    }

    fn algorithm(&self) -> &str {
        ES256_ALGORITHM
    }

    fn sign<'a>(
        &'a self,
        message: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(async move { Ok(self.sign_bytes(message)?.to_vec()) })
    }

    fn sign_blocking(&self, message: &[u8]) -> Result<Vec<u8>> {
        Ok(self.sign_bytes(message)?.to_vec())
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
    let now = jiff::Timestamp::now();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match parse_signed_receipt_value(item) {
            Ok(receipt) => out.push(verify_signed_receipt_at(&receipt, keys, Some(&now))),
            Err(e) => out.push(Err(failure(VerifyFailureKind::Schema, None, e.to_string()))),
        }
    }
    Ok(out)
}

/// Summary object for CLI JSON output.
pub fn verify_report(ok: bool, key_id: Option<&str>, reason: Option<&str>) -> Value {
    let mut map = Map::new();
    map.insert("valid".into(), json!(ok));
    if let Some(id) = key_id {
        map.insert("keyId".into(), json!(id));
    }
    if let Some(reason) = reason {
        map.insert("reason".into(), json!(reason));
    }
    Value::Object(map)
}

static RECEIPT_COUNTER: AtomicU64 = AtomicU64::new(0);

fn fresh_receipt_id() -> String {
    let millis = jiff::Timestamp::now().as_millisecond();
    let count = RECEIPT_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("receipt-{millis}-{count}")
}

fn iso_now() -> String {
    jiff::Timestamp::now().to_string()
}

/// Builds and strictly validates an unsigned receipt body (#433).
///
/// A body with both `offerHash` and `method` (supplied as arguments) is
/// version 2; neither is version 1; only one is an error. Missing `id` and
/// `issuedAt` are filled in, matching the TypeScript builder.
pub fn build_receipt(
    fields: &Map<String, Value>,
    offer_hash: Option<&str>,
    method: Option<&str>,
) -> Result<Value> {
    let mut body = fields.clone();
    let has_offer_in_fields = body.get("offerHash").is_some_and(|value| !value.is_null());
    let has_method_in_fields = body.get("method").is_some_and(|value| !value.is_null());
    let has_expiry = body.get("expiresAt").is_some_and(|value| !value.is_null());
    match (offer_hash, method) {
        (Some(hash), Some(method)) => {
            if hash.is_empty() || method.is_empty() {
                return Err(Error::CorruptReceipt(
                    "offerHash and method must be non-empty strings".into(),
                ));
            }
            body.insert("version".into(), json!(2));
            body.insert("offerHash".into(), json!(hash));
            body.insert("method".into(), json!(method));
        }
        (None, None) => {
            if has_offer_in_fields || has_method_in_fields || has_expiry {
                let present: Vec<&str> = [
                    ("offerHash", has_offer_in_fields),
                    ("method", has_method_in_fields),
                    ("expiresAt", has_expiry),
                ]
                .into_iter()
                .filter_map(|(name, present)| present.then_some(name))
                .collect();
                return Err(Error::CorruptReceipt(format!(
                    "a v2 receipt needs both offerHash and method; got only {}",
                    present.join(", ")
                )));
            }
            body.insert("version".into(), json!(1));
        }
        _ => {
            return Err(Error::CorruptReceipt(
                "offerHash and method must be given together (invalid-receipt)".into(),
            ))
        }
    }
    if body
        .get("id")
        .and_then(Value::as_str)
        .is_none_or(|id| id.is_empty())
        && !body.contains_key("id")
    {
        body.insert("id".into(), json!(fresh_receipt_id()));
    }
    if !body.contains_key("issuedAt") {
        body.insert("issuedAt".into(), json!(iso_now()));
    }
    validate_receipt_body(&Value::Object(body.clone())).map_err(Error::CorruptReceipt)?;
    Ok(Value::Object(body))
}
