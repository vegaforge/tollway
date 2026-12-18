//! x402 V2 exact-scheme payer on Stellar.
//!
//! Wire format (mirrors `packages/client/src/x402-settler.ts`):
//! - The 402 response carries `PAYMENT-REQUIRED`: standard base64 of the
//!   `PaymentRequired` JSON.
//! - The payer retries with `PAYMENT-SIGNATURE`: standard base64 of the
//!   `PaymentPayload` JSON.
//! - The service answers with `TOLLWAY-RECEIPT`: base64 of the signed receipt JSON.
//!
//! Spend limits: the payer only accepts a requirement whose asset matches the
//! approved offer and whose amount is at most the approved maximum. The policy
//! engine is the spend authority, as in the TypeScript settler.
//!
//! The Soroban authorization preimage is XDR. This crate does not encode XDR;
//! the caller passes the encoded `HashIdPreimage` bytes and this module signs
//! `sha256(preimage)` with Ed25519.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{parse_amount, Error, Result};

pub const PAYMENT_REQUIRED_HEADER: &str = "PAYMENT-REQUIRED";
pub const PAYMENT_SIGNATURE_HEADER: &str = "PAYMENT-SIGNATURE";
pub const TOLLWAY_RECEIPT_HEADER: &str = "TOLLWAY-RECEIPT";
pub const EXACT_SCHEME: &str = "exact";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRequirements {
    pub scheme: String,
    pub network: String,
    pub asset: String,
    pub amount: String,
    pub pay_to: String,
    pub max_timeout_seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRequired {
    pub x402_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub resource: Value,
    pub accepts: Vec<PaymentRequirements>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentPayload {
    pub x402_version: u32,
    pub payload: Value,
    pub accepted: PaymentRequirements,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<Value>,
}

/// The offer the policy engine approved: one asset, one payee and network, and
/// at most `max_amount` base units. A requirement that differs in any of them
/// is never signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedOffer {
    pub asset: String,
    /// The payee, as the offer names it (`G...` or `C...`).
    pub pay_to: String,
    /// The CAIP-2 network, for example `stellar:testnet`.
    pub network: String,
    pub max_amount: u128,
}

/// Decodes a `PAYMENT-REQUIRED` header value.
pub fn decode_payment_required(header: &str) -> Result<PaymentRequired> {
    let bytes = B64.decode(header.trim())?;
    serde_json::from_slice(&bytes)
        .map_err(|e| Error::InvalidHeader(format!("PAYMENT-REQUIRED: {e}")))
}

/// Encodes a `PAYMENT-SIGNATURE` header value.
pub fn encode_payment_signature(payload: &PaymentPayload) -> Result<String> {
    Ok(B64.encode(serde_json::to_vec(payload)?))
}

/// Decodes a `TOLLWAY-RECEIPT` header value into raw JSON. Receipt parsing and
/// verification live in the receipt store and the receipt module.
pub fn decode_receipt_header(header: &str) -> Result<Value> {
    let bytes = B64.decode(header.trim())?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Picks the first `exact` requirement on the approved asset whose amount fits
/// the approved maximum. Returns an error if none fits.
pub fn select_requirement(
    required: &PaymentRequired,
    approved: &ApprovedOffer,
) -> Result<PaymentRequirements> {
    for req in &required.accepts {
        if req.scheme != EXACT_SCHEME
            || req.asset != approved.asset
            || req.pay_to != approved.pay_to
            || req.network != approved.network
        {
            continue;
        }
        let amount = parse_amount(&req.amount)?;
        if amount <= approved.max_amount {
            return Ok(req.clone());
        }
    }
    Err(Error::NoRequirement(format!(
        "no exact requirement on {} to {} on {} up to {}",
        approved.asset, approved.pay_to, approved.network, approved.max_amount
    )))
}

/// Signs Soroban authorization preimages. Implement this for a keypair held in
/// the caller's wallet or HSM.
pub trait AuthSigner {
    /// The payer's Stellar account as a `G...` strkey.
    fn account(&self) -> &str;
    /// Signs the 32-byte digest of the authorization preimage.
    fn sign_digest(&self, digest: &[u8; 32]) -> Result<[u8; 64]>;
}

/// An Ed25519 signer over a raw 32-byte seed. The strkey is supplied by the caller
/// because strkey encoding is not implemented in this crate yet.
pub struct Ed25519AuthSigner {
    key: SigningKey,
    account: String,
}

impl Ed25519AuthSigner {
    pub fn new(seed: [u8; 32], account: impl Into<String>) -> Self {
        Self {
            key: SigningKey::from_bytes(&seed),
            account: account.into(),
        }
    }
}

impl AuthSigner for Ed25519AuthSigner {
    fn account(&self) -> &str {
        &self.account
    }

    fn sign_digest(&self, digest: &[u8; 32]) -> Result<[u8; 64]> {
        Ok(self.key.sign(digest).to_bytes())
    }
}

/// Builds the `exact` payload for a chosen requirement.
///
/// `auth_preimage_xdr` is the XDR `HashIdPreimage` for the SEP-41 transfer
/// authorization, built by the caller. The signature covers `sha256(preimage)`.
pub fn build_exact_payload<S: AuthSigner + ?Sized>(
    signer: &S,
    required: &PaymentRequired,
    requirement: &PaymentRequirements,
    auth_preimage_xdr: &[u8],
    expiration_ledger: u32,
) -> Result<PaymentPayload> {
    let digest: [u8; 32] = Sha256::digest(auth_preimage_xdr).into();
    let signature = signer.sign_digest(&digest)?;
    let payload = serde_json::json!({
        "authorization": {
            "from": signer.account(),
            "to": requirement.pay_to,
            "asset": requirement.asset,
            "amount": requirement.amount,
            "expirationLedger": expiration_ledger,
            "preimageSha256": hex(&digest),
            "signature": B64.encode(signature),
        }
    });
    Ok(PaymentPayload {
        x402_version: required.x402_version,
        payload,
        accepted: requirement.clone(),
        resource: Some(required.resource.clone()),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
