//! Durable one-way channel state with compare-and-set writes.
//!
//! Mirrors `packages/server/src/channel-store.ts`. The gate writes vouchers
//! and the settlement module closes channels; both change a record only
//! through [`ChannelStore::compare_and_set`], so two processes sharing a store
//! cannot both accept a voucher at the same sequence.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// `open` accepts vouchers. `settling` is frozen. `closed` is final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelStatus {
    Open,
    Settling,
    Closed,
}

impl ChannelStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelStatus::Open => "open",
            ChannelStatus::Settling => "settling",
            ChannelStatus::Closed => "closed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open" => Some(ChannelStatus::Open),
            "settling" => Some(ChannelStatus::Settling),
            "closed" => Some(ChannelStatus::Closed),
            _ => None,
        }
    }
}

/// A voucher the service accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptedVoucher {
    /// 1 for the first voucher accepted on the channel, then +1 per voucher.
    pub sequence: u64,
    /// Total the funder has committed, in base units. Cumulative, not a delta.
    pub cumulative_amount: String,
    /// The funder's Ed25519 signature over the channel's commitment bytes (128 hex).
    pub signature: String,
    pub accepted_at: u64,
}

/// One closed channel's outcome, for reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSettlementRecord {
    pub channel_id: String,
    pub settled_amount: String,
    pub returned_remainder: String,
    pub tx_hash: String,
}

/// A voucher handed to `@stellar/mpp` whose outcome is not recorded yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingVoucher {
    #[serde(flatten)]
    pub voucher: AcceptedVoucher,
    /// `"voucher"` or `"close"`.
    pub action: String,
}

/// Present once a close has been started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSettlement {
    pub started_at: u64,
    /// `"service"` or `"agent"`.
    pub trigger: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance_before: Option<String>,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<ChannelSettlementRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<u64>,
}

/// A channel's stored state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRecord {
    pub channel_id: String,
    pub network: String,
    pub payer: String,
    pub pay_to: String,
    pub asset: String,
    pub commitment_key: String,
    pub refund_waiting_period: u64,
    pub registered_at: u64,
    pub status: ChannelStatus,
    /// Bumped by one on every write. CAS writes only when the stored version matches.
    pub version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<AcceptedVoucher>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingVoucher>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settlement: Option<ChannelSettlement>,
}

/// Durable channel state. Every change is a compare-and-set on `version`.
pub trait ChannelStore: Send + Sync {
    fn get(&self, channel_id: &str) -> Result<Option<ChannelRecord>, String>;
    /// Writes `next` only if the stored version is `expected_version` (0 when
    /// no record exists) and `next.version == expected_version + 1`.
    fn compare_and_set(
        &self,
        channel_id: &str,
        expected_version: u64,
        next: &ChannelRecord,
    ) -> Result<bool, String>;
    fn list(&self) -> Result<Vec<ChannelRecord>, String>;
}

/// An in-process [`ChannelStore`]. Records are cloned in and out.
#[derive(Default)]
pub struct InMemoryChannelStore {
    records: Mutex<HashMap<String, ChannelRecord>>,
}

impl InMemoryChannelStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ChannelStore for InMemoryChannelStore {
    fn get(&self, channel_id: &str) -> Result<Option<ChannelRecord>, String> {
        Ok(self
            .records
            .lock()
            .expect("poisoned")
            .get(channel_id)
            .cloned())
    }

    fn compare_and_set(
        &self,
        channel_id: &str,
        expected_version: u64,
        next: &ChannelRecord,
    ) -> Result<bool, String> {
        if next.channel_id != channel_id || next.version != expected_version + 1 {
            return Ok(false);
        }
        let mut records = self.records.lock().expect("poisoned");
        let current = records.get(channel_id).map(|r| r.version).unwrap_or(0);
        if current != expected_version {
            return Ok(false);
        }
        records.insert(channel_id.to_string(), next.clone());
        Ok(true)
    }

    fn list(&self) -> Result<Vec<ChannelRecord>, String> {
        Ok(self
            .records
            .lock()
            .expect("poisoned")
            .values()
            .cloned()
            .collect())
    }
}

/// Caps on-chain closes per fee-payer key in a rolling window.
pub trait CloseRateGuard: Send + Sync {
    /// Counts one close. `Ok(false)`, counting nothing, when the cap is reached.
    fn try_acquire(&self, fee_payer: &str, now_ms: u64) -> Result<bool, String>;
}

/// An in-process [`CloseRateGuard`] with a sliding window.
pub struct InMemoryCloseRateGuard {
    max_closes: usize,
    window_ms: u64,
    sent: Mutex<HashMap<String, Vec<u64>>>,
}

impl InMemoryCloseRateGuard {
    pub fn new(max_closes: usize, window_ms: u64) -> Result<Self, String> {
        if max_closes == 0 || window_ms == 0 {
            return Err("invalid-store-config: maxCloses and windowMs must be positive".into());
        }
        Ok(Self {
            max_closes,
            window_ms,
            sent: Mutex::new(HashMap::new()),
        })
    }
}

impl CloseRateGuard for InMemoryCloseRateGuard {
    fn try_acquire(&self, fee_payer: &str, now_ms: u64) -> Result<bool, String> {
        let mut sent = self.sent.lock().expect("poisoned");
        let recent = sent.entry(fee_payer.to_string()).or_default();
        recent.retain(|at| now_ms.saturating_sub(*at) < self.window_ms);
        if recent.len() >= self.max_closes {
            return Ok(false);
        }
        recent.push(now_ms);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, version: u64) -> ChannelRecord {
        ChannelRecord {
            channel_id: id.into(),
            network: "testnet".into(),
            payer: "G".into(),
            pay_to: "G".into(),
            asset: "C".into(),
            commitment_key: "G".into(),
            refund_waiting_period: 0,
            registered_at: 1,
            status: ChannelStatus::Open,
            version,
            latest: None,
            pending: None,
            settlement: None,
        }
    }

    #[test]
    fn cas_writes_only_on_matching_version() {
        let store = InMemoryChannelStore::new();
        let next = record("ch", 1);
        assert!(store.compare_and_set("ch", 0, &next).unwrap());
        let mut conflict = record("ch", 1);
        conflict.status = ChannelStatus::Closed;
        assert!(!store.compare_and_set("ch", 0, &conflict).unwrap());
        let mut ok = record("ch", 2);
        ok.status = ChannelStatus::Closed;
        assert!(store.compare_and_set("ch", 1, &ok).unwrap());
        assert_eq!(
            store.get("ch").unwrap().unwrap().status,
            ChannelStatus::Closed
        );
    }

    #[test]
    fn close_rate_guard_caps_within_window() {
        let guard = InMemoryCloseRateGuard::new(2, 1_000).unwrap();
        assert!(guard.try_acquire("f", 0).unwrap());
        assert!(guard.try_acquire("f", 10).unwrap());
        assert!(!guard.try_acquire("f", 20).unwrap());
        assert!(guard.try_acquire("f", 1_010).unwrap());
    }
}
