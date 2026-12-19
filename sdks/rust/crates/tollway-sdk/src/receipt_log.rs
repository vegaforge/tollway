//! Hash-chained receipt log with signed checkpoints and offline verification
//! (`docs/receipt-log.md`).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

use crate::canonical::canonical_json;
use crate::keyset::KeySet;
use crate::receipt::{
    parse_signed_receipt_value, verify_signature_with_keyset, verify_signed_receipt_at,
    ReceiptSignature, ReceiptSigner, SignedReceipt, VerifyFailure, VerifyFailureKind,
};
use crate::{Error, Result};

pub const RECEIPT_LOG_GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
pub const RECEIPT_LOG_CHECKPOINT_TYPE: &str = "tollway-receipt-log-checkpoint";
const MAX_SAFE_INTEGER: u64 = (1u64 << 53) - 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiptLogEntry {
    pub seq: u64,
    pub prev_hash: String,
    pub receipt: SignedReceipt,
    pub appended_at: String,
    pub entry_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptLogHead {
    pub size: usize,
    pub head_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiptLogCheckpoint {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u64,
    pub log_id: String,
    pub size: u64,
    pub head_hash: String,
    pub issued_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReceiptLogCheckpoint {
    pub checkpoint: ReceiptLogCheckpoint,
    pub signature: ReceiptSignature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptLogFailureKind {
    MalformedEntry,
    GapOrReorder,
    BrokenLink,
    ModifiedEntry,
    ReceiptSignature,
    Truncated,
    CheckpointMismatch,
    InvalidCheckpoint,
}

impl ReceiptLogFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MalformedEntry => "malformed-entry",
            Self::GapOrReorder => "gap-or-reorder",
            Self::BrokenLink => "broken-link",
            Self::ModifiedEntry => "modified-entry",
            Self::ReceiptSignature => "receipt-signature",
            Self::Truncated => "truncated",
            Self::CheckpointMismatch => "checkpoint-mismatch",
            Self::InvalidCheckpoint => "invalid-checkpoint",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptLogVerification {
    Valid {
        size: usize,
        head_hash: String,
    },
    Invalid {
        kind: ReceiptLogFailureKind,
        seq: Option<usize>,
        reason: String,
    },
}

impl ReceiptLogVerification {
    pub fn valid(&self) -> bool {
        matches!(self, Self::Valid { .. })
    }
}

fn invalid(kind: ReceiptLogFailureKind, seq: Option<usize>, reason: impl Into<String>) -> ReceiptLogVerification {
    ReceiptLogVerification::Invalid {
        kind,
        seq,
        reason: reason.into(),
    }
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    bytes_to_hex(&Sha256::digest(bytes))
}

fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn parse_timestamp(text: &str) -> std::result::Result<jiff::Timestamp, String> {
    if !(text.contains('T') && (text.ends_with('Z') || text.contains('+'))) {
        return Err(format!("invalid ISO 8601 timestamp {text}"));
    }
    text.parse::<jiff::Timestamp>()
        .map_err(|_| format!("invalid ISO 8601 timestamp {text}"))
}

fn check_object_fields(
    object: &Map<String, Value>,
    allowed: &[&str],
    prefix: &str,
) -> std::result::Result<(), String> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{prefix}{key}: unrecognized key"));
        }
    }
    Ok(())
}

fn string_field<'a>(
    object: &'a Map<String, Value>,
    field: &str,
    prefix: &str,
) -> std::result::Result<&'a str, String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{prefix}{field}: expected non-empty string"))
}

/// Computes `entryHash`: SHA-256 over the canonical bytes of every field but
/// `entryHash`.
pub fn compute_receipt_log_entry_hash(
    seq: u64,
    prev_hash: &str,
    receipt: &SignedReceipt,
    appended_at: &str,
) -> Result<String> {
    let mut fields = Map::new();
    fields.insert("seq".into(), json!(seq));
    fields.insert("prevHash".into(), json!(prev_hash));
    fields.insert("receipt".into(), serde_json::to_value(receipt)?);
    fields.insert("appendedAt".into(), json!(appended_at));
    Ok(sha256_hex(canonical_json(&Value::Object(fields)).as_bytes()))
}

pub fn parse_receipt_log_entry(value: &Value) -> std::result::Result<ReceiptLogEntry, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "entry is not an object".to_string())?;
    check_object_fields(
        object,
        &["seq", "prevHash", "receipt", "appendedAt", "entryHash"],
        "",
    )?;
    let seq = object
        .get("seq")
        .and_then(Value::as_u64)
        .filter(|seq| *seq <= MAX_SAFE_INTEGER)
        .ok_or_else(|| "seq: expected a non-negative safe integer".to_string())?;
    let prev_hash = string_field(object, "prevHash", "")?;
    if !is_hash(prev_hash) {
        return Err("prevHash: expected a lowercase hex SHA-256 digest".into());
    }
    let receipt = parse_signed_receipt_value(
        object
            .get("receipt")
            .ok_or_else(|| "receipt: expected signed receipt".to_string())?,
    )
    .map_err(|error| format!("receipt: {error}"))?;
    let appended_at = string_field(object, "appendedAt", "")?;
    parse_timestamp(appended_at)?;
    let entry_hash = string_field(object, "entryHash", "")?;
    if !is_hash(entry_hash) {
        return Err("entryHash: expected a lowercase hex SHA-256 digest".into());
    }
    Ok(ReceiptLogEntry {
        seq,
        prev_hash: prev_hash.to_string(),
        receipt,
        appended_at: appended_at.to_string(),
        entry_hash: entry_hash.to_string(),
    })
}

pub fn parse_receipt_log_checkpoint(
    value: &Value,
) -> std::result::Result<ReceiptLogCheckpoint, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "checkpoint is not an object".to_string())?;
    check_object_fields(
        object,
        &["type", "version", "logId", "size", "headHash", "issuedAt"],
        "",
    )?;
    if string_field(object, "type", "")? != RECEIPT_LOG_CHECKPOINT_TYPE {
        return Err("type: expected tollway-receipt-log-checkpoint".into());
    }
    if object.get("version").and_then(Value::as_u64) != Some(1) {
        return Err("version: expected 1".into());
    }
    let log_id = string_field(object, "logId", "")?.to_string();
    let size = object
        .get("size")
        .and_then(Value::as_u64)
        .filter(|size| *size <= MAX_SAFE_INTEGER)
        .ok_or_else(|| "size: expected a non-negative safe integer".to_string())?;
    let head_hash = string_field(object, "headHash", "")?;
    if !is_hash(head_hash) {
        return Err("headHash: expected a lowercase hex SHA-256 digest".into());
    }
    let issued_at = string_field(object, "issuedAt", "")?;
    parse_timestamp(issued_at)?;
    Ok(ReceiptLogCheckpoint {
        kind: RECEIPT_LOG_CHECKPOINT_TYPE.into(),
        version: 1,
        log_id,
        size,
        head_hash: head_hash.to_string(),
        issued_at: issued_at.to_string(),
    })
}

pub fn parse_signed_checkpoint(
    value: &Value,
) -> std::result::Result<SignedReceiptLogCheckpoint, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "signed checkpoint is not an object".to_string())?;
    check_object_fields(object, &["checkpoint", "signature"], "")?;
    let checkpoint = parse_receipt_log_checkpoint(
        object
            .get("checkpoint")
            .ok_or_else(|| "checkpoint: expected object".to_string())?,
    )?;
    let signature = object
        .get("signature")
        .cloned()
        .ok_or_else(|| "signature: expected object".to_string())?;
    let signature_object = signature
        .as_object()
        .ok_or_else(|| "signature: expected object".to_string())?;
    check_object_fields(signature_object, &["keyId", "algorithm", "value"], "signature.")?;
    for field in ["keyId", "algorithm", "value"] {
        string_field(signature_object, field, "signature.")?;
    }
    let signature: ReceiptSignature =
        serde_json::from_value(signature).map_err(|error| format!("signature: {error}"))?;
    Ok(SignedReceiptLogCheckpoint {
        checkpoint,
        signature,
    })
}

pub fn verify_signed_checkpoint(
    candidate: &Value,
    keys: &KeySet,
    log_id: Option<&str>,
    now: Option<&jiff::Timestamp>,
) -> std::result::Result<SignedReceiptLogCheckpoint, VerifyFailure> {
    let parsed = parse_signed_checkpoint(candidate).map_err(|reason| VerifyFailure {
        kind: VerifyFailureKind::Schema,
        key_id: None,
        reason,
    })?;
    if let Some(expected) = log_id {
        if parsed.checkpoint.log_id != expected {
            return Err(VerifyFailure {
                kind: VerifyFailureKind::Schema,
                key_id: None,
                reason: format!(
                    "checkpoint is for log \"{}\", expected \"{expected}\"",
                    parsed.checkpoint.log_id
                ),
            });
        }
    }
    let issued = parse_timestamp(&parsed.checkpoint.issued_at).map_err(|reason| VerifyFailure {
        kind: VerifyFailureKind::Schema,
        key_id: None,
        reason,
    })?;
    let current = now.copied().unwrap_or_else(jiff::Timestamp::now);
    let message_value = serde_json::to_value(&parsed.checkpoint).map_err(|error| VerifyFailure {
        kind: VerifyFailureKind::Schema,
        key_id: None,
        reason: error.to_string(),
    })?;
    verify_signature_with_keyset(
        canonical_json(&message_value).as_bytes(),
        &parsed.signature,
        keys,
        Some(&issued),
        &current,
    )?;
    Ok(parsed)
}

/// Verifies a log from entry 0, reporting the first failing seq and why.
/// Never panics on malformed entries. Without `keys` only chain consistency
/// is checked.
pub fn verify_receipt_log(
    entries: &[Value],
    keys: Option<&KeySet>,
    checkpoint: Option<&Value>,
    log_id: Option<&str>,
) -> ReceiptLogVerification {
    let now = jiff::Timestamp::now();
    let anchor = if let Some(candidate) = checkpoint {
        let Some(keys) = keys else {
            return invalid(
                ReceiptLogFailureKind::InvalidCheckpoint,
                None,
                "a checkpoint was given without a verifier for its signature",
            );
        };
        match verify_signed_checkpoint(candidate, keys, log_id, Some(&now)) {
            Ok(parsed) => Some(parsed.checkpoint),
            Err(failure) => {
                return invalid(
                    ReceiptLogFailureKind::InvalidCheckpoint,
                    None,
                    failure.reason,
                )
            }
        }
    } else {
        None
    };

    let mut hashes: Vec<String> = Vec::with_capacity(entries.len());
    let mut prev_hash = RECEIPT_LOG_GENESIS_HASH.to_string();
    for (position, value) in entries.iter().enumerate() {
        let entry = match parse_receipt_log_entry(value) {
            Ok(entry) => entry,
            Err(reason) => {
                return invalid(
                    ReceiptLogFailureKind::MalformedEntry,
                    Some(position),
                    reason,
                )
            }
        };
        if entry.seq != position as u64 {
            return invalid(
                ReceiptLogFailureKind::GapOrReorder,
                Some(position),
                format!("entry at position {position} has seq {}", entry.seq),
            );
        }
        if entry.prev_hash != prev_hash {
            return invalid(
                ReceiptLogFailureKind::BrokenLink,
                Some(position),
                format!(
                    "prevHash does not match the entryHash of seq {}",
                    position.saturating_sub(1)
                ),
            );
        }
        let computed = match compute_receipt_log_entry_hash(
            entry.seq,
            &entry.prev_hash,
            &entry.receipt,
            &entry.appended_at,
        ) {
            Ok(hash) => hash,
            Err(error) => {
                return invalid(
                    ReceiptLogFailureKind::ModifiedEntry,
                    Some(position),
                    error.to_string(),
                )
            }
        };
        if computed != entry.entry_hash {
            return invalid(
                ReceiptLogFailureKind::ModifiedEntry,
                Some(position),
                "entryHash does not match the entry's contents",
            );
        }
        if let Some(keys) = keys {
            let appended = match parse_timestamp(&entry.appended_at) {
                Ok(timestamp) => timestamp,
                Err(reason) => {
                    return invalid(
                        ReceiptLogFailureKind::MalformedEntry,
                        Some(position),
                        reason,
                    )
                }
            };
            if let Err(failure) =
                verify_signed_receipt_at(&entry.receipt, keys, Some(&appended))
            {
                return invalid(
                    ReceiptLogFailureKind::ReceiptSignature,
                    Some(position),
                    failure.reason,
                );
            }
        }
        hashes.push(entry.entry_hash.clone());
        prev_hash = entry.entry_hash;
    }

    if let Some(anchor) = anchor {
        if entries.len() < anchor.size as usize {
            return invalid(
                ReceiptLogFailureKind::Truncated,
                Some(entries.len()),
                format!(
                    "log has {} entries; the checkpoint covers {}",
                    entries.len(),
                    anchor.size
                ),
            );
        }
        let anchored_hash = if anchor.size == 0 {
            RECEIPT_LOG_GENESIS_HASH.to_string()
        } else {
            hashes[anchor.size as usize - 1].clone()
        };
        if anchored_hash != anchor.head_hash {
            return invalid(
                ReceiptLogFailureKind::CheckpointMismatch,
                if anchor.size == 0 {
                    None
                } else {
                    Some(anchor.size as usize - 1)
                },
                "the log does not match the checkpoint's headHash",
            );
        }
    }

    ReceiptLogVerification::Valid {
        size: entries.len(),
        head_hash: prev_hash,
    }
}

/// Storage behind a receipt log. `append` must refuse an entry that does not
/// extend the current head with `receipt-log-conflict`.
pub trait ReceiptLogStore: Send + Sync {
    fn head(&self) -> Result<ReceiptLogHead>;
    fn append(&self, entry: &ReceiptLogEntry) -> Result<()>;
    fn read(&self, from_seq: usize, limit: usize) -> Result<Vec<ReceiptLogEntry>>;
}

pub fn assert_extends_head(head: &ReceiptLogHead, entry: &ReceiptLogEntry) -> Result<()> {
    if entry.seq as usize != head.size || entry.prev_hash != head.head_hash {
        return Err(Error::CorruptReceiptLog(format!(
            "entry seq {} does not extend the log head (size {})",
            entry.seq, head.size
        )));
    }
    Ok(())
}

#[derive(Default)]
pub struct MemoryReceiptLogStore {
    entries: Mutex<Vec<ReceiptLogEntry>>,
}

impl MemoryReceiptLogStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ReceiptLogStore for MemoryReceiptLogStore {
    fn head(&self) -> Result<ReceiptLogHead> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log store lock poisoned".into()))?;
        Ok(ReceiptLogHead {
            size: entries.len(),
            head_hash: entries
                .last()
                .map(|entry| entry.entry_hash.clone())
                .unwrap_or_else(|| RECEIPT_LOG_GENESIS_HASH.to_string()),
        })
    }

    fn append(&self, entry: &ReceiptLogEntry) -> Result<()> {
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log store lock poisoned".into()))?;
        let head = ReceiptLogHead {
            size: entries.len(),
            head_hash: entries
                .last()
                .map(|last| last.entry_hash.clone())
                .unwrap_or_else(|| RECEIPT_LOG_GENESIS_HASH.to_string()),
        };
        assert_extends_head(&head, entry)?;
        entries.push(entry.clone());
        Ok(())
    }

    fn read(&self, from_seq: usize, limit: usize) -> Result<Vec<ReceiptLogEntry>> {
        if limit == 0 {
            return Err(Error::CorruptReceiptLog(
                "limit must be a positive integer".into(),
            ));
        }
        let entries = self
            .entries
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log store lock poisoned".into()))?;
        Ok(entries
            .iter()
            .skip(from_seq)
            .take(limit)
            .cloned()
            .collect())
    }
}

pub struct ReceiptLog {
    store: Box<dyn ReceiptLogStore>,
    log_id: String,
    keys: KeySet,
    signer: Option<Box<dyn ReceiptSigner>>,
    lock: Mutex<()>,
    latest: Mutex<Option<SignedReceiptLogCheckpoint>>,
}

impl ReceiptLog {
    pub fn new(
        store: Box<dyn ReceiptLogStore>,
        log_id: impl Into<String>,
        keys: KeySet,
        signer: Option<Box<dyn ReceiptSigner>>,
    ) -> Result<Self> {
        let log_id = log_id.into();
        if log_id.is_empty() {
            return Err(Error::CorruptReceiptLog("logId must not be empty".into()));
        }
        Ok(Self {
            store,
            log_id,
            keys,
            signer,
            lock: Mutex::new(()),
            latest: Mutex::new(None),
        })
    }

    pub fn log_id(&self) -> &str {
        &self.log_id
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.lock
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log lock poisoned".into()))
    }

    pub fn append(&self, value: &Value) -> Result<ReceiptLogEntry> {
        let parsed = parse_signed_receipt_value(value)?;
        let _guard = self.lock()?;
        let now = jiff::Timestamp::now();
        verify_signed_receipt_at(&parsed, &self.keys, Some(&now)).map_err(|failure| {
            Error::CorruptReceipt(format!("receipt not appended: {}", failure.reason))
        })?;
        let head = self.store.head()?;
        let appended_at = now.to_string();
        let entry_hash = compute_receipt_log_entry_hash(
            head.size as u64,
            &head.head_hash,
            &parsed,
            &appended_at,
        )?;
        let entry = ReceiptLogEntry {
            seq: head.size as u64,
            prev_hash: head.head_hash,
            receipt: parsed,
            appended_at,
            entry_hash,
        };
        self.store.append(&entry)?;
        Ok(entry)
    }

    pub fn head(&self) -> Result<ReceiptLogHead> {
        let _guard = self.lock()?;
        self.store.head()
    }

    pub fn read(&self, from_seq: usize, limit: usize) -> Result<Vec<ReceiptLogEntry>> {
        self.store.read(from_seq, limit)
    }

    pub fn checkpoint(&self) -> Result<SignedReceiptLogCheckpoint> {
        let _guard = self.lock()?;
        let head = self.store.head()?;
        let signer = self.signer.as_deref().ok_or_else(|| {
            Error::InvalidSigningKey("the receipt log has no signer for checkpoints".into())
        })?;
        let checkpoint = ReceiptLogCheckpoint {
            kind: RECEIPT_LOG_CHECKPOINT_TYPE.into(),
            version: 1,
            log_id: self.log_id.clone(),
            size: head.size as u64,
            head_hash: head.head_hash,
            issued_at: jiff::Timestamp::now().to_string(),
        };
        let message = serde_json::to_value(&checkpoint)?;
        let signature = signer.sign_blocking(canonical_json(&message).as_bytes())?;
        let signed = SignedReceiptLogCheckpoint {
            checkpoint,
            signature: ReceiptSignature {
                algorithm: signer.algorithm().to_string(),
                key_id: signer.key_id().to_string(),
                value: B64.encode(signature),
            },
        };
        *self
            .latest
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log lock poisoned".into()))? =
            Some(signed.clone());
        Ok(signed)
    }

    pub fn latest_checkpoint(&self) -> Result<Option<SignedReceiptLogCheckpoint>> {
        Ok(self
            .latest
            .lock()
            .map_err(|_| Error::CorruptReceiptLog("receipt log lock poisoned".into()))?
            .clone())
    }
}
