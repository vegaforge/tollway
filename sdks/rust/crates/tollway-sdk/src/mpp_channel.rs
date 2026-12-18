//! MPP channel client: open a channel, sign cumulative commitments, close.
//!
//! Amounts in a channel are cumulative and in base units. Each voucher is an
//! Ed25519 signature over the commitment bytes the channel contract returns from
//! `prepare_commitment`. This module does not call the contract: the caller passes
//! in the commitment bytes, and the client tracks the last signed cumulative so a
//! voucher can never decrease.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub const METHOD_STELLAR_CHANNEL: &str = "stellar/channel";
/// The default refund waiting period the service expects, in ledgers (about one day).
pub const DEFAULT_MIN_REFUND_WAITING_PERIOD: u32 = 17_280;

/// Parameters for opening a channel. The contract is deployed by the funder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenChannelParams {
    /// Channel contract address (`C...`).
    pub channel_id: String,
    /// Funder account (`G...`), the on-chain payer.
    pub from: String,
    /// Recipient account (`G...`) that closes the channel to collect.
    pub to: String,
    pub asset: String,
    /// Total deposit in base units.
    pub deposit: String,
    /// Ed25519 commitment key (32 bytes, hex) fixed at deployment.
    pub commitment_key_hex: String,
}

/// One signed voucher: a cumulative amount and its signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedCommitment {
    pub channel_id: String,
    /// Cumulative amount in base units, as a decimal string.
    pub cumulative_amount: String,
    /// Sequence number: 1 for the first voucher, then one more per voucher.
    pub sequence: u64,
    /// Base64 Ed25519 signature over the commitment bytes.
    pub signature: String,
}

/// The request that closes a channel. The recipient submits it on chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseRequest {
    pub channel_id: String,
    pub cumulative_amount: String,
    pub signature: String,
}

/// Tracks one funder's channel and signs cumulative commitments.
pub struct ChannelClient {
    params: OpenChannelParams,
    key: SigningKey,
    last_cumulative: u128,
    last_signature: String,
    sequence: u64,
    closed: bool,
}

impl ChannelClient {
    /// Opens the local client for a channel. `funder_seed` is the Ed25519 seed that
    /// matches `commitment_key_hex`. The on-chain open transaction is built elsewhere.
    pub fn open(params: OpenChannelParams, funder_seed: [u8; 32]) -> Result<Self> {
        let key = SigningKey::from_bytes(&funder_seed);
        let expected = hex_decode(&params.commitment_key_hex)?;
        if expected.len() != 32 || key.verifying_key().as_bytes()[..] != expected[..] {
            return Err(Error::Channel(
                "funder seed does not match the commitment key".into(),
            ));
        }
        Ok(Self {
            params,
            key,
            last_cumulative: 0,
            last_signature: String::new(),
            sequence: 0,
            closed: false,
        })
    }

    pub fn params(&self) -> &OpenChannelParams {
        &self.params
    }

    /// Signs a voucher that raises the cumulative amount by `increment` base units.
    /// `commitment_bytes` is what the contract's `prepare_commitment` returns for the
    /// new cumulative amount; the caller fetches it.
    pub fn sign_commitment(
        &mut self,
        increment: u128,
        new_cumulative: u128,
        commitment_bytes: &[u8],
    ) -> Result<SignedCommitment> {
        if self.closed {
            return Err(Error::Channel("channel is closed".into()));
        }
        if increment == 0 {
            return Err(Error::Channel("voucher increment must be positive".into()));
        }
        let expected = self
            .last_cumulative
            .checked_add(increment)
            .ok_or_else(|| Error::Channel("cumulative amount overflows".into()))?;
        if new_cumulative != expected {
            return Err(Error::Channel(format!(
                "new cumulative {new_cumulative} must equal previous {} plus increment {increment}",
                self.last_cumulative
            )));
        }
        let deposit: u128 = crate::parse_amount(&self.params.deposit)?;
        if new_cumulative > deposit {
            return Err(Error::Channel(format!(
                "cumulative {new_cumulative} exceeds deposit {deposit}"
            )));
        }
        let signature = self.key.sign(commitment_bytes);
        self.last_cumulative = new_cumulative;
        self.sequence += 1;
        self.last_signature = B64.encode(signature.to_bytes());
        Ok(SignedCommitment {
            channel_id: self.params.channel_id.clone(),
            cumulative_amount: new_cumulative.to_string(),
            sequence: self.sequence,
            signature: self.last_signature.clone(),
        })
    }

    /// Builds the close request from the latest signed voucher. Returns an error if
    /// nothing has been signed yet.
    pub fn close(&mut self) -> Result<CloseRequest> {
        if self.sequence == 0 {
            return Err(Error::Channel("no commitment has been signed".into()));
        }
        self.closed = true;
        Ok(CloseRequest {
            channel_id: self.params.channel_id.clone(),
            cumulative_amount: self.last_cumulative.to_string(),
            signature: self.last_signature.clone(),
        })
    }
}

/// Builds the `Authorization` header for a voucher: `Payment <base64 credential>`.
pub fn voucher_header(commitment: &SignedCommitment) -> Result<String> {
    let body = serde_json::to_vec(&serde_json::json!({
        "method": METHOD_STELLAR_CHANNEL,
        "channelId": commitment.channel_id,
        "cumulativeAmount": commitment.cumulative_amount,
        "signature": commitment.signature,
    }))?;
    Ok(format!("Payment {}", B64.encode(body)))
}

fn hex_decode(input: &str) -> Result<Vec<u8>> {
    if input.len() % 2 != 0 {
        return Err(Error::Channel("commitment key hex has odd length".into()));
    }
    (0..input.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&input[i..i + 2], 16)
                .map_err(|_| Error::Channel("commitment key is not hex".into()))
        })
        .collect()
}
