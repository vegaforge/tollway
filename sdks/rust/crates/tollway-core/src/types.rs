use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettlementModel {
    #[serde(rename = "x402")]
    X402,
    #[serde(rename = "mpp-charge")]
    MppCharge,
    #[serde(rename = "mpp-channel")]
    MppChannel,
}

impl SettlementModel {
    pub const X402: &'static str = "x402";
    pub const MPP_CHARGE: &'static str = "mpp-charge";
    pub const MPP_CHANNEL: &'static str = "mpp-channel";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StellarNetwork {
    Testnet,
    Mainnet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentOffer {
    pub resource: String,
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: StellarNetwork,
    pub models: Vec<SettlementModel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mpp_session_supported: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facilitator_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}
