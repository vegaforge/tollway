//! MPP charge settler: pays per request with a Soroban SAC transfer credential.
//!
//! The service answers 402 with a `WWW-Authenticate: Payment ...` challenge. The
//! payer builds a SAC `transfer` for the challenge amount, signs it, and retries
//! with `Authorization: Payment <base64 credential>`.

use base64::{
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL},
    Engine,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::x402::{ApprovedOffer, AuthSigner};
use crate::{parse_amount, Error, Result};

pub const AUTHORIZATION_HEADER: &str = "Authorization";
pub const WWW_AUTHENTICATE_HEADER: &str = "WWW-Authenticate";
pub const METHOD_STELLAR: &str = "stellar";
pub const INTENT_CHARGE: &str = "charge";

/// A parsed `WWW-Authenticate: Payment` challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub id: String,
    pub realm: String,
    pub method: String,
    pub intent: String,
    /// Decoded `request` parameter: amount, asset and recipient.
    pub request: ChargeRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChargeRequest {
    /// Base units, as a decimal string.
    pub amount: String,
    /// SAC contract address (`C...`). `mppx` names this field `currency`.
    #[serde(alias = "currency")]
    pub asset: String,
    /// Recipient account or contract (`G...` or `C...`).
    pub recipient: String,
    /// Network details. `methodDetails.network` names the CAIP-2 network.
    #[serde(
        default,
        rename = "methodDetails",
        skip_serializing_if = "Option::is_none"
    )]
    pub method_details: Option<MethodDetails>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

/// The credential sent back in `Authorization: Payment`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChargeCredential {
    pub challenge_id: String,
    pub method: String,
    pub intent: String,
    pub payload: Value,
}

/// Parses the `Payment` scheme parameters from a `WWW-Authenticate` value.
///
/// Accepts `Payment id="...", realm="...", method="...", intent="...", request="<base64 JSON>"`.
pub fn parse_challenge(header: &str) -> Result<Challenge> {
    let rest = header.trim().strip_prefix("Payment ").ok_or_else(|| {
        Error::InvalidHeader("WWW-Authenticate is not a Payment challenge".into())
    })?;
    let mut id = None;
    let mut realm = None;
    let mut method = None;
    let mut intent = None;
    let mut request = None;
    for part in split_params(rest) {
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| Error::InvalidHeader(format!("bad parameter {part:?}")))?;
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "id" => id = Some(value),
            "realm" => realm = Some(value),
            "method" => method = Some(value),
            "intent" => intent = Some(value),
            "request" => request = Some(value),
            _ => {}
        }
    }
    // `mppx` encodes the request as unpadded base64url.
    let request = request.ok_or_else(|| Error::InvalidHeader("challenge has no request".into()))?;
    let request_json = B64_URL.decode(request.trim_end_matches('='))?;
    let request: ChargeRequest = serde_json::from_slice(&request_json)?;
    parse_amount(&request.amount)?;
    Ok(Challenge {
        id: id.ok_or_else(|| Error::InvalidHeader("challenge has no id".into()))?,
        realm: realm.unwrap_or_default(),
        method: method.unwrap_or_default(),
        intent: intent.unwrap_or_default(),
        request,
    })
}

/// Splits comma-separated parameters, honouring quoted values that contain commas.
fn split_params(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            ',' if !in_quotes => {
                parts.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

/// Checks that a challenge is one this payer will pay, before any signing: the
/// Stellar charge method, the approved asset, payee and network, and an amount
/// within the approved maximum. A challenge that does not name its network is
/// refused rather than guessed.
pub fn check_challenge(challenge: &Challenge, approved: &ApprovedOffer) -> Result<()> {
    if challenge.method != METHOD_STELLAR || challenge.intent != INTENT_CHARGE {
        return Err(Error::NoRequirement(format!(
            "challenge is {}/{}, expected {METHOD_STELLAR}/{INTENT_CHARGE}",
            challenge.method, challenge.intent
        )));
    }
    if challenge.request.asset != approved.asset {
        return Err(Error::NoRequirement(format!(
            "challenge asset {} is not approved",
            challenge.request.asset
        )));
    }
    if challenge.request.recipient != approved.pay_to {
        return Err(Error::NoRequirement(format!(
            "challenge pays {}, not the approved payee {}",
            challenge.request.recipient, approved.pay_to
        )));
    }
    let named = challenge
        .request
        .method_details
        .as_ref()
        .and_then(|details| details.network.as_deref());
    if named != Some(approved.network.as_str()) {
        return Err(Error::NoRequirement(format!(
            "challenge is for network {}, not {}",
            named.unwrap_or("(none)"),
            approved.network
        )));
    }
    let amount = parse_amount(&challenge.request.amount)?;
    if amount > approved.max_amount {
        return Err(Error::NoRequirement(format!(
            "challenge amount {amount} exceeds approved {}",
            approved.max_amount
        )));
    }
    Ok(())
}

/// Builds the SAC transfer credential. `auth_preimage_xdr` is the caller-built XDR
/// preimage for `transfer(from, to, amount)`, signed by `signer`.
pub fn build_sac_transfer_credential<S: AuthSigner>(
    signer: &S,
    challenge: &Challenge,
    auth_preimage_xdr: &[u8],
    expiration_ledger: u32,
) -> Result<ChargeCredential> {
    use sha2::{Digest, Sha256};
    let digest: [u8; 32] = Sha256::digest(auth_preimage_xdr).into();
    let signature = signer.sign_digest(&digest)?;
    Ok(ChargeCredential {
        challenge_id: challenge.id.clone(),
        method: METHOD_STELLAR.into(),
        intent: INTENT_CHARGE.into(),
        payload: serde_json::json!({
            "type": "sac-transfer",
            "from": signer.account(),
            "to": challenge.request.recipient,
            "asset": challenge.request.asset,
            "amount": challenge.request.amount,
            "expirationLedger": expiration_ledger,
            "signature": B64.encode(signature),
        }),
    })
}

/// Encodes the `Authorization` header value.
pub fn authorization_header(credential: &ChargeCredential) -> Result<String> {
    Ok(format!(
        "Payment {}",
        B64.encode(serde_json::to_vec(credential)?)
    ))
}
