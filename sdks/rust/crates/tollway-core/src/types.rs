//! Settlement, network and payment offer wire types (#551).
//!
//! Field names match the TypeScript `PaymentOffer` in
//! `packages/core/src/types.ts`.

use serde::{Deserialize, Serialize};

use crate::network::Network;

/// The settlement models a payment offer can list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettlementModel {
    /// x402 V2 exact scheme.
    #[serde(rename = "x402")]
    X402,
    /// MPP charge.
    #[serde(rename = "mpp-charge")]
    MppCharge,
    /// MPP channel.
    #[serde(rename = "mpp-channel")]
    MppChannel,
}

impl SettlementModel {
    /// Wire name for the x402 model.
    pub const X402: &'static str = "x402";
    /// Wire name for the MPP charge model.
    pub const MPP_CHARGE: &'static str = "mpp-charge";
    /// Wire name for the MPP channel model.
    pub const MPP_CHANNEL: &'static str = "mpp-channel";
}

/// Tollway's view of a 402 challenge offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentOffer {
    /// Resource URL the offer pays for.
    pub resource: String,
    /// Amount in base units, as an integer string.
    pub amount: String,
    /// Asset identifier: `native`, a contract address, or `CODE:ISSUER`.
    pub asset: String,
    /// Payee Stellar account address.
    pub pay_to: String,
    /// Stellar network the payment settles on.
    pub network: Network,
    /// Settlement models the service accepts.
    pub models: Vec<SettlementModel>,
    /// Whether the service supports MPP sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mpp_session_supported: Option<bool>,
    /// Facilitator URL, when the offer names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facilitator_url: Option<String>,
    /// Quote token, when the offer carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payment_offer_uses_camel_case_wire_names() {
        let offer = PaymentOffer {
            resource: "https://example.test/paid".to_string(),
            amount: "1000".to_string(),
            asset: "native".to_string(),
            pay_to: "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7".to_string(),
            network: Network::Testnet,
            models: vec![SettlementModel::X402, SettlementModel::MppCharge],
            mpp_session_supported: Some(true),
            facilitator_url: None,
            quote: None,
        };
        let value = serde_json::to_value(&offer).expect("serialize offer");
        assert_eq!(value["payTo"], offer.pay_to);
        assert_eq!(value["network"], "testnet");
        assert_eq!(value["models"][0], "x402");
        assert_eq!(value["mppSessionSupported"], true);
        assert!(value.get("facilitatorUrl").is_none());
        let parsed: PaymentOffer = serde_json::from_value(value).expect("deserialize offer");
        assert_eq!(parsed, offer);
    }
}
