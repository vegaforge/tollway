//! Reconciliation: compare settlements with receipts and report drift.
//!
//! Port of `packages/reconcile/src/*` with the stream integrity rules from
//! `docs/adr/ADR-2026-11-18-reconcile-stream-integrity.md`. Result shape and
//! statuses match `@vegaforge/tollway-reconcile`.

use std::collections::BTreeMap;

/// One stored cumulative commitment, as the channel manager recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitmentRecord {
    pub channel_id: String,
    pub sequence: u32,
    pub cumulative_amount: String,
}

/// What actually settled on chain when the channel closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementRecord {
    pub channel_id: String,
    pub settled_amount: String,
    pub returned_remainder: String,
    pub tx_hash: String,
}

/// What a reconciliation result is about: a channel, or a settlement transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationSubject {
    Channel { channel_id: String },
    Transaction { tx_hash: String, network: String },
}

impl ReconciliationSubject {
    /// Stable string for a subject: the channel id or the transaction hash.
    pub fn id(&self) -> &str {
        match self {
            Self::Channel { channel_id } => channel_id,
            Self::Transaction { tx_hash, .. } => tx_hash,
        }
    }
}

/// Channel-stream drift kinds (stream integrity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChannelDriftKind {
    UnderSettled,
    OverSettled,
    MissingCommitment,
    UnexpectedRemainder,
    SequenceGap,
    MalformedRecord,
    NonMonotonicCumulative,
    ForeignCommitment,
    DuplicateSequence,
}

/// Charge-confirmation drift kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChargeDriftKind {
    TxFailed,
    TxNotFound,
    TransferMissing,
    AmountMismatch,
    PayeeMismatch,
    PayerMismatch,
    AssetMismatch,
    NetworkMismatch,
}

/// Open-channel drift kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpenChannelDriftKind {
    ClosedOnChain,
    FunderMismatch,
    TokenMismatch,
    RecipientMismatch,
    BalanceMismatch,
}

/// Every drift kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DriftKind {
    Channel(ChannelDriftKind),
    Charge(ChargeDriftKind),
    OpenChannel(OpenChannelDriftKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift {
    pub kind: DriftKind,
    pub detail: String,
}

/// The outcome of one reconciliation.
///
/// - `Ok`: checked and consistent.
/// - `Drift`: checked, and the records disagree with each other or the chain.
/// - `Unverifiable`: the chain no longer has the data. Not drift.
/// - `Retryable`: the check could not run this time. Never ok, never drift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationResult {
    Ok {
        subject: ReconciliationSubject,
    },
    Drift {
        subject: ReconciliationSubject,
        drift: Vec<Drift>,
    },
    Unverifiable {
        subject: ReconciliationSubject,
        reason: String,
    },
    Retryable {
        subject: ReconciliationSubject,
        reason: String,
    },
}

impl ReconciliationResult {
    pub fn subject(&self) -> &ReconciliationSubject {
        match self {
            Self::Ok { subject }
            | Self::Drift { subject, .. }
            | Self::Unverifiable { subject, .. }
            | Self::Retryable { subject, .. } => subject,
        }
    }

    /// `true` only for the `Ok` status, so `if result.is_ok()` reads as
    /// "confirmed clean".
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok { .. })
    }

    /// TS-shaped status string: `ok`, `drift`, `unverifiable`, `retryable`.
    pub fn status(&self) -> &'static str {
        match self {
            Self::Ok { .. } => "ok",
            Self::Drift { .. } => "drift",
            Self::Unverifiable { .. } => "unverifiable",
            Self::Retryable { .. } => "retryable",
        }
    }
}

/// Optional suppression hook: return true to suppress a detected drift item.
pub type SuppressFn<'a> = &'a dyn Fn(&Drift, &ReconciliationSubject) -> bool;

fn parse_amount(value: &str, field: &str) -> Result<u128, Drift> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Drift {
            kind: DriftKind::Channel(ChannelDriftKind::MalformedRecord),
            detail: format!("{field} \"{value}\" is not a valid non-negative integer string"),
        });
    }
    value.parse::<u128>().map_err(|_| Drift {
        kind: DriftKind::Channel(ChannelDriftKind::MalformedRecord),
        detail: format!("{field} \"{value}\" is not a valid non-negative integer string"),
    })
}

fn build_result(
    subject: ReconciliationSubject,
    mut drifts: Vec<Drift>,
    suppress: Option<SuppressFn<'_>>,
) -> ReconciliationResult {
    if let Some(suppress) = suppress {
        drifts.retain(|d| !suppress(d, &subject));
    }
    if drifts.is_empty() {
        ReconciliationResult::Ok { subject }
    } else {
        ReconciliationResult::Drift {
            subject,
            drift: drifts,
        }
    }
}

/// Reconciles a channel's commitment stream against its on-chain close.
///
/// Stream integrity rules hold: a gap or reorder in the event stream is
/// detected, not silently skipped. Duplicate sequences are reported; where
/// they disagree the highest amount counts, so ambiguity can only add drift.
/// Cumulative amounts must never decrease. Settlement is compared to the
/// highest cumulative ever committed.
pub fn reconcile_channel(
    commitments: &[CommitmentRecord],
    settlement: &SettlementRecord,
    suppress: Option<SuppressFn<'_>>,
) -> ReconciliationResult {
    let subject = ReconciliationSubject::Channel {
        channel_id: settlement.channel_id.clone(),
    };
    let mut drifts: Vec<Drift> = Vec::new();

    let settled = match parse_amount(&settlement.settled_amount, "settledAmount") {
        Ok(a) => a,
        Err(drift) => {
            drifts.push(drift);
            return build_result(subject, drifts, suppress);
        }
    };
    let remainder = match parse_amount(&settlement.returned_remainder, "returnedRemainder") {
        Ok(a) => a,
        Err(drift) => {
            drifts.push(drift);
            return build_result(subject, drifts, suppress);
        }
    };

    // Foreign commitments can neither cause nor hide drift here.
    let mut own: Vec<&CommitmentRecord> = Vec::new();
    for commitment in commitments {
        if commitment.channel_id == settlement.channel_id {
            own.push(commitment);
        } else {
            drifts.push(Drift {
                kind: DriftKind::Channel(ChannelDriftKind::ForeignCommitment),
                detail: format!(
                    "commitment at sequence {} belongs to channel {}, not {}; excluded from the amount checks",
                    commitment.sequence, commitment.channel_id, settlement.channel_id
                ),
            });
        }
    }

    if own.is_empty() {
        if settled > 0 {
            drifts.push(Drift {
                kind: DriftKind::Channel(ChannelDriftKind::MissingCommitment),
                detail: format!(
                    "settlement settled {} but no commitment records found for channel {}",
                    settlement.settled_amount, settlement.channel_id
                ),
            });
        }
        return build_result(subject, drifts, suppress);
    }

    // Highest amount at each sequence. Duplicates that disagree only add drift.
    let mut by_sequence: BTreeMap<u32, (u128, usize)> = BTreeMap::new();
    for entry in own {
        let parsed = match parse_amount(&entry.cumulative_amount, "commitments[].cumulativeAmount")
        {
            Ok(a) => a,
            Err(drift) => {
                drifts.push(drift);
                return build_result(subject, drifts, suppress);
            }
        };
        by_sequence
            .entry(entry.sequence)
            .and_modify(|(amount, count)| {
                if parsed > *amount {
                    *amount = parsed;
                }
                *count += 1;
            })
            .or_insert((parsed, 1));
    }

    let sequences: Vec<u32> = by_sequence.keys().copied().collect();
    for (i, sequence) in sequences.iter().enumerate() {
        let (amount, count) = by_sequence[sequence];
        if count > 1 {
            drifts.push(Drift {
                kind: DriftKind::Channel(ChannelDriftKind::DuplicateSequence),
                detail: format!(
                    "sequence {sequence} appears {count} times; the highest amount, {amount}, is used for the settlement check"
                ),
            });
        }
        // Sequences must start at 0 and be contiguous.
        if *sequence != i as u32 {
            drifts.push(Drift {
                kind: DriftKind::Channel(ChannelDriftKind::SequenceGap),
                detail: format!(
                    "sequence gap at position {i}: expected sequence {i}, got {sequence}"
                ),
            });
            break;
        }
    }

    // Cumulative amounts never go down. Report the first decrease.
    let mut previous: Option<(u32, u128)> = None;
    let mut highest: (u32, u128) = (*sequences.first().unwrap_or(&0), 0);
    let mut reported_decrease = false;
    for sequence in &sequences {
        let (amount, _) = by_sequence[sequence];
        if let Some((prev_seq, prev_amount)) = previous {
            if amount < prev_amount && !reported_decrease {
                drifts.push(Drift {
                    kind: DriftKind::Channel(ChannelDriftKind::NonMonotonicCumulative),
                    detail: format!(
                        "cumulative amount fell from {prev_amount} at sequence {prev_seq} to {amount} at sequence {sequence}"
                    ),
                });
                reported_decrease = true;
            }
        }
        if amount > highest.1 {
            highest = (*sequence, amount);
        }
        previous = Some((*sequence, amount));
    }

    let expected = highest.1;
    let expected_text = expected.to_string();

    if settled < expected {
        drifts.push(Drift {
            kind: DriftKind::Channel(ChannelDriftKind::UnderSettled),
            detail: format!(
                "channel settled {} but last commitment was {expected_text} (sequence {}); shortfall: {}",
                settlement.settled_amount,
                highest.0,
                expected - settled
            ),
        });
    } else if settled > expected {
        drifts.push(Drift {
            kind: DriftKind::Channel(ChannelDriftKind::OverSettled),
            detail: format!(
                "channel settled {} but last commitment was only {expected_text} (sequence {}); excess: {}",
                settlement.settled_amount,
                highest.0,
                settled - expected
            ),
        });
    }

    if settled + remainder == 0 && expected > 0 {
        drifts.push(Drift {
            kind: DriftKind::Channel(ChannelDriftKind::UnexpectedRemainder),
            detail: format!(
                "settled ({}) + returnedRemainder ({}) is zero but commitments totalled {expected_text}; channel funds appear lost",
                settlement.settled_amount, settlement.returned_remainder
            ),
        });
    }

    build_result(subject, drifts, suppress)
}

/// A SEP-41 token transfer the chain reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainTransfer {
    pub contract: String,
    pub from: String,
    pub to: String,
    pub amount: String,
}

/// A settlement transaction as the chain reader parsed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainTransaction {
    pub network_passphrase: String,
    pub status: ChainTxStatus,
    pub transfers: Vec<ChainTransfer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainTxStatus {
    Success,
    Failed,
    NotFound,
}

/// The receipt fields confirmation compares, plus the settlement's hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeReceipt {
    pub payer: String,
    pub payee: String,
    pub amount: String,
    pub asset: String,
    pub network: String,
    pub network_passphrase: String,
    pub issued_at: String,
    pub tx_hash: String,
    /// Token contract the receipt's asset resolves to on `network`.
    pub asset_contract: String,
}

/// What the chain says about one charge receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChargeConfirmation {
    Confirmed,
    Drift { drift: Vec<Drift> },
    Unverifiable { reason: String },
    Retryable { reason: String },
}

/// Compares a receipt with the transaction its settlement names.
/// `receipt.asset_contract` is the token contract for the receipt's asset.
pub fn confirm_charge(receipt: &ChargeReceipt, tx: &ChainTransaction) -> ChargeConfirmation {
    if tx.network_passphrase != receipt.network_passphrase {
        return ChargeConfirmation::Drift {
            drift: vec![Drift {
                kind: DriftKind::Charge(ChargeDriftKind::NetworkMismatch),
                detail: format!(
                    "the receipt names {} (\"{}\"), but the RPC server is on \"{}\"",
                    receipt.network, receipt.network_passphrase, tx.network_passphrase
                ),
            }],
        };
    }

    match tx.status {
        ChainTxStatus::NotFound => {
            return ChargeConfirmation::Drift {
                drift: vec![Drift {
                    kind: DriftKind::Charge(ChargeDriftKind::TxNotFound),
                    detail: format!(
                        "expected transaction {} on {} inside the RPC retention window, but it is not there",
                        receipt.tx_hash, receipt.network
                    ),
                }],
            };
        }
        ChainTxStatus::Failed => {
            return ChargeConfirmation::Drift {
                drift: vec![Drift {
                    kind: DriftKind::Charge(ChargeDriftKind::TxFailed),
                    detail: format!(
                        "expected transaction {} to have succeeded, but it failed",
                        receipt.tx_hash
                    ),
                }],
            };
        }
        ChainTxStatus::Success => {}
    }

    let expected = ChainTransfer {
        contract: receipt.asset_contract.clone(),
        from: receipt.payer.clone(),
        to: receipt.payee.clone(),
        amount: receipt.amount.clone(),
    };

    let Some((first, rest)) = tx.transfers.split_first() else {
        return ChargeConfirmation::Drift {
            drift: vec![Drift {
                kind: DriftKind::Charge(ChargeDriftKind::TransferMissing),
                detail: format!(
                    "expected a transfer of {} on {} from {} to {} in transaction {}, but it moved no token",
                    expected.amount, expected.contract, expected.from, expected.to, receipt.tx_hash
                ),
            }],
        };
    };

    let closest = closest_transfer(first, rest, &expected);
    let drift = describe_differences(closest, &expected, &receipt.tx_hash);
    if drift.is_empty() {
        ChargeConfirmation::Confirmed
    } else {
        ChargeConfirmation::Drift { drift }
    }
}

fn closest_transfer<'a>(
    first: &'a ChainTransfer,
    rest: &'a [ChainTransfer],
    expected: &ChainTransfer,
) -> &'a ChainTransfer {
    let mut best = first;
    let mut best_score = transfer_score(first, expected);
    for candidate in rest {
        let score = transfer_score(candidate, expected);
        if score > best_score {
            best = candidate;
            best_score = score;
        }
    }
    best
}

fn transfer_score(actual: &ChainTransfer, expected: &ChainTransfer) -> u32 {
    let mut score = 0;
    if actual.contract == expected.contract {
        score += 1;
    }
    if actual.from == expected.from {
        score += 1;
    }
    if actual.to == expected.to {
        score += 1;
    }
    if actual.amount == expected.amount {
        score += 1;
    }
    score
}

fn describe_differences(
    closest: &ChainTransfer,
    expected: &ChainTransfer,
    tx_hash: &str,
) -> Vec<Drift> {
    let mut drift = Vec::new();
    if closest.contract != expected.contract {
        drift.push(Drift {
            kind: DriftKind::Charge(ChargeDriftKind::AssetMismatch),
            detail: format!(
                "the closest transfer in {tx_hash} was emitted by token contract {}, not {}",
                closest.contract, expected.contract
            ),
        });
    }
    if closest.from != expected.from {
        drift.push(Drift {
            kind: DriftKind::Charge(ChargeDriftKind::PayerMismatch),
            detail: format!(
                "the closest transfer in {tx_hash} moved funds from {}, not {}",
                closest.from, expected.from
            ),
        });
    }
    if closest.to != expected.to {
        drift.push(Drift {
            kind: DriftKind::Charge(ChargeDriftKind::PayeeMismatch),
            detail: format!(
                "the closest transfer in {tx_hash} moved funds to {}, not {}",
                closest.to, expected.to
            ),
        });
    }
    if closest.amount != expected.amount {
        drift.push(Drift {
            kind: DriftKind::Charge(ChargeDriftKind::AmountMismatch),
            detail: format!(
                "the closest transfer in {tx_hash} moved {}, not {}",
                closest.amount, expected.amount
            ),
        });
    }
    drift
}

/// Cursor-based resume position for a reconciliation run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cursor {
    pub position: String,
}

impl Cursor {
    pub fn new(position: impl Into<String>) -> Self {
        Self {
            position: position.into(),
        }
    }
}

/// One page of subjects to reconcile.
#[derive(Debug, Clone)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<Cursor>,
}

/// A source of reconciliation subjects (channel settlements or receipts).
pub trait ReconciliationSource<T> {
    fn page(&mut self, cursor: Option<&Cursor>) -> Page<T>;
}

/// Stores the last cursor so a run can resume after an interruption.
pub trait CursorStore {
    fn load(&self, run_id: &str) -> Option<Cursor>;
    fn save(&mut self, run_id: &str, cursor: &Cursor);
}

/// In-memory cursor store for tests and short-lived runs.
#[derive(Debug, Default, Clone)]
pub struct MemoryCursorStore {
    cursors: BTreeMap<String, Cursor>,
}

impl MemoryCursorStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CursorStore for MemoryCursorStore {
    fn load(&self, run_id: &str) -> Option<Cursor> {
        self.cursors.get(run_id).cloned()
    }

    fn save(&mut self, run_id: &str, cursor: &Cursor) {
        self.cursors.insert(run_id.to_string(), cursor.clone());
    }
}

/// In-memory page source over a fixed slice, used for tests and resume checks.
#[derive(Debug, Clone)]
pub struct MemorySource<T> {
    items: Vec<T>,
    page_size: usize,
}

impl<T: Clone> MemorySource<T> {
    pub fn new(items: Vec<T>, page_size: usize) -> Self {
        Self {
            items,
            page_size: page_size.max(1),
        }
    }
}

impl<T: Clone> ReconciliationSource<T> for MemorySource<T> {
    fn page(&mut self, cursor: Option<&Cursor>) -> Page<T> {
        let start: usize = cursor.and_then(|c| c.position.parse().ok()).unwrap_or(0);
        if start >= self.items.len() {
            return Page {
                items: Vec::new(),
                next: None,
            };
        }
        let end = (start + self.page_size).min(self.items.len());
        let next = if end < self.items.len() {
            Some(Cursor::new(end.to_string()))
        } else {
            None
        };
        Page {
            items: self.items[start..end].to_vec(),
            next,
        }
    }
}

/// Result of one reconciliation run over a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationOutcome {
    pub results: Vec<ReconciliationResult>,
    /// Cursor after the last processed page; resume from here after a stop.
    pub cursor: Option<Cursor>,
}

/// Drives a source page by page, applying `check` and saving the cursor.
///
/// A gap or reorder in the event stream is detected by [`reconcile_channel`];
/// this runner only advances the cursor past successfully processed pages so
/// an interrupted run resumes without silently skipping subjects.
pub fn run_reconciliation<T, S, F>(
    source: &mut S,
    store: &mut dyn CursorStore,
    run_id: &str,
    mut check: F,
) -> ReconciliationOutcome
where
    S: ReconciliationSource<T>,
    F: FnMut(&T) -> ReconciliationResult,
{
    let mut results = Vec::new();
    let mut cursor = store.load(run_id);
    loop {
        let page = source.page(cursor.as_ref());
        for item in &page.items {
            results.push(check(item));
        }
        match page.next {
            Some(next) => {
                store.save(run_id, &next);
                cursor = Some(next);
            }
            None => {
                if let Some(c) = &cursor {
                    store.save(run_id, c);
                }
                return ReconciliationOutcome {
                    results,
                    cursor: cursor.clone(),
                };
            }
        }
    }
}

/// Versioned report shape matching `@vegaforge/tollway-reconcile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationReportEntry {
    pub subject: String,
    pub status: String,
    pub ok: bool,
    pub drift: Vec<Drift>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationReportTotals {
    pub total: usize,
    pub ok: usize,
    pub drifted: usize,
    pub unverifiable: usize,
    pub retryable: usize,
    pub drift_items: usize,
    pub by_drift_kind: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationReport {
    pub version: u32,
    pub generated_at: String,
    pub totals: ReconciliationReportTotals,
    pub entries: Vec<ReconciliationReportEntry>,
}

pub const RECONCILIATION_REPORT_VERSION: u32 = 1;

fn drift_kind_key(kind: DriftKind) -> String {
    match kind {
        DriftKind::Channel(ChannelDriftKind::UnderSettled) => "under-settled".into(),
        DriftKind::Channel(ChannelDriftKind::OverSettled) => "over-settled".into(),
        DriftKind::Channel(ChannelDriftKind::MissingCommitment) => "missing-commitment".into(),
        DriftKind::Channel(ChannelDriftKind::UnexpectedRemainder) => "unexpected-remainder".into(),
        DriftKind::Channel(ChannelDriftKind::SequenceGap) => "sequence-gap".into(),
        DriftKind::Channel(ChannelDriftKind::MalformedRecord) => "malformed-record".into(),
        DriftKind::Channel(ChannelDriftKind::NonMonotonicCumulative) => {
            "non-monotonic-cumulative".into()
        }
        DriftKind::Channel(ChannelDriftKind::ForeignCommitment) => "foreign-commitment".into(),
        DriftKind::Channel(ChannelDriftKind::DuplicateSequence) => "duplicate-sequence".into(),
        DriftKind::Charge(ChargeDriftKind::TxFailed) => "tx-failed".into(),
        DriftKind::Charge(ChargeDriftKind::TxNotFound) => "tx-not-found".into(),
        DriftKind::Charge(ChargeDriftKind::TransferMissing) => "transfer-missing".into(),
        DriftKind::Charge(ChargeDriftKind::AmountMismatch) => "amount-mismatch".into(),
        DriftKind::Charge(ChargeDriftKind::PayeeMismatch) => "payee-mismatch".into(),
        DriftKind::Charge(ChargeDriftKind::PayerMismatch) => "payer-mismatch".into(),
        DriftKind::Charge(ChargeDriftKind::AssetMismatch) => "asset-mismatch".into(),
        DriftKind::Charge(ChargeDriftKind::NetworkMismatch) => "network-mismatch".into(),
        DriftKind::OpenChannel(OpenChannelDriftKind::ClosedOnChain) => "closed-on-chain".into(),
        DriftKind::OpenChannel(OpenChannelDriftKind::FunderMismatch) => "funder-mismatch".into(),
        DriftKind::OpenChannel(OpenChannelDriftKind::TokenMismatch) => "token-mismatch".into(),
        DriftKind::OpenChannel(OpenChannelDriftKind::RecipientMismatch) => {
            "recipient-mismatch".into()
        }
        DriftKind::OpenChannel(OpenChannelDriftKind::BalanceMismatch) => "balance-mismatch".into(),
    }
}

/// Builds a versioned report from reconciliation results.
pub fn build_reconciliation_report(
    results: &[ReconciliationResult],
    generated_at: impl Into<String>,
) -> ReconciliationReport {
    let mut by_drift_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut ok = 0;
    let mut drifted = 0;
    let mut unverifiable = 0;
    let mut retryable = 0;
    let mut drift_items = 0;

    let entries: Vec<ReconciliationReportEntry> = results
        .iter()
        .map(|result| {
            let (drift, reason) = match result {
                ReconciliationResult::Ok { .. } => {
                    ok += 1;
                    (Vec::new(), None)
                }
                ReconciliationResult::Drift { drift, .. } => {
                    drifted += 1;
                    drift_items += drift.len();
                    for item in drift {
                        *by_drift_kind.entry(drift_kind_key(item.kind)).or_insert(0) += 1;
                    }
                    (drift.clone(), None)
                }
                ReconciliationResult::Unverifiable { reason, .. } => {
                    unverifiable += 1;
                    (Vec::new(), Some(reason.clone()))
                }
                ReconciliationResult::Retryable { reason, .. } => {
                    retryable += 1;
                    (Vec::new(), Some(reason.clone()))
                }
            };
            ReconciliationReportEntry {
                subject: result.subject().id().to_string(),
                status: result.status().to_string(),
                ok: result.is_ok(),
                drift,
                reason,
            }
        })
        .collect();

    ReconciliationReport {
        version: RECONCILIATION_REPORT_VERSION,
        generated_at: generated_at.into(),
        totals: ReconciliationReportTotals {
            total: results.len(),
            ok,
            drifted,
            unverifiable,
            retryable,
            drift_items,
            by_drift_kind,
        },
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commitment(channel: &str, sequence: u32, amount: &str) -> CommitmentRecord {
        CommitmentRecord {
            channel_id: channel.to_string(),
            sequence,
            cumulative_amount: amount.to_string(),
        }
    }

    fn settlement(channel: &str, settled: &str, remainder: &str) -> SettlementRecord {
        SettlementRecord {
            channel_id: channel.to_string(),
            settled_amount: settled.to_string(),
            returned_remainder: remainder.to_string(),
            tx_hash: "TX".to_string(),
        }
    }

    fn drift_kinds(result: &ReconciliationResult) -> Vec<DriftKind> {
        match result {
            ReconciliationResult::Drift { drift, .. } => drift.iter().map(|d| d.kind).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn clean_stream_settles_ok() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "10"), commitment("c1", 1, "25")],
            &settlement("c1", "25", "0"),
            None,
        );
        assert!(result.is_ok());
        assert_eq!(result.status(), "ok");
    }

    #[test]
    fn under_settled_is_drift() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "100")],
            &settlement("c1", "40", "0"),
            None,
        );
        assert!(!result.is_ok());
        assert!(drift_kinds(&result).contains(&DriftKind::Channel(ChannelDriftKind::UnderSettled)));
    }

    #[test]
    fn over_settled_is_drift() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "10")],
            &settlement("c1", "20", "0"),
            None,
        );
        assert!(drift_kinds(&result).contains(&DriftKind::Channel(ChannelDriftKind::OverSettled)));
    }

    #[test]
    fn decreasing_stream_is_never_ok() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "100"), commitment("c1", 1, "40")],
            &settlement("c1", "40", "0"),
            None,
        );
        assert!(!result.is_ok());
        assert!(drift_kinds(&result).contains(&DriftKind::Channel(
            ChannelDriftKind::NonMonotonicCumulative
        )));
    }

    #[test]
    fn foreign_commitment_is_reported_and_excluded() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "10"), commitment("other", 1, "999")],
            &settlement("c1", "10", "0"),
            None,
        );
        assert!(
            drift_kinds(&result).contains(&DriftKind::Channel(ChannelDriftKind::ForeignCommitment))
        );
    }

    #[test]
    fn sequence_gap_is_detected() {
        let result = reconcile_channel(
            &[commitment("c1", 0, "10"), commitment("c1", 2, "20")],
            &settlement("c1", "20", "0"),
            None,
        );
        assert!(drift_kinds(&result).contains(&DriftKind::Channel(ChannelDriftKind::SequenceGap)));
    }

    #[test]
    fn duplicate_sequence_is_detected() {
        let result = reconcile_channel(
            &[
                commitment("c1", 0, "10"),
                commitment("c1", 0, "15"),
                commitment("c1", 1, "15"),
            ],
            &settlement("c1", "15", "0"),
            None,
        );
        assert!(
            drift_kinds(&result).contains(&DriftKind::Channel(ChannelDriftKind::DuplicateSequence))
        );
    }

    #[test]
    fn subject_id_matches_ts_shape() {
        let subject = ReconciliationSubject::Transaction {
            tx_hash: "ABC".to_string(),
            network: "stellar".to_string(),
        };
        assert_eq!(subject.id(), "ABC");
    }

    #[test]
    fn resume_after_interrupted_run() {
        let mut source2 = MemorySource::new(vec![10u32, 20, 30], 1);
        let mut store2 = MemoryCursorStore::new();
        store2.save("run2", &Cursor::new("1"));
        let resumed = run_reconciliation(&mut source2, &mut store2, "run2", |_| {
            ReconciliationResult::Ok {
                subject: ReconciliationSubject::Channel {
                    channel_id: "c".into(),
                },
            }
        });
        // Resumed from index 1: processed 20 and 30 only.
        assert_eq!(resumed.results.len(), 2);
    }

    #[test]
    fn charge_confirmation_matches_fields() {
        let receipt = ChargeReceipt {
            payer: "P".into(),
            payee: "Y".into(),
            amount: "100".into(),
            asset: "USDC".into(),
            network: "stellar".into(),
            network_passphrase: "Test SDF Network ; September 2015".into(),
            issued_at: "2026-01-01T00:00:00Z".into(),
            tx_hash: "TX".into(),
            asset_contract: "C".into(),
        };
        let tx = ChainTransaction {
            network_passphrase: "Test SDF Network ; September 2015".into(),
            status: ChainTxStatus::Success,
            transfers: vec![ChainTransfer {
                contract: "C".into(),
                from: "P".into(),
                to: "Y".into(),
                amount: "100".into(),
            }],
        };
        assert_eq!(confirm_charge(&receipt, &tx), ChargeConfirmation::Confirmed);

        let bad = ChainTransaction {
            transfers: vec![ChainTransfer {
                contract: "C".into(),
                from: "P".into(),
                to: "OTHER".into(),
                amount: "100".into(),
            }],
            ..tx.clone()
        };
        match confirm_charge(&receipt, &bad) {
            ChargeConfirmation::Drift { drift } => {
                assert!(drift
                    .iter()
                    .any(|d| d.kind == DriftKind::Charge(ChargeDriftKind::PayeeMismatch)));
            }
            other => panic!("expected drift, got {other:?}"),
        }
    }

    #[test]
    fn report_totals_match_ts_shape() {
        let results = vec![
            ReconciliationResult::Ok {
                subject: ReconciliationSubject::Channel {
                    channel_id: "a".into(),
                },
            },
            ReconciliationResult::Drift {
                subject: ReconciliationSubject::Channel {
                    channel_id: "b".into(),
                },
                drift: vec![Drift {
                    kind: DriftKind::Channel(ChannelDriftKind::UnderSettled),
                    detail: "x".into(),
                }],
            },
            ReconciliationResult::Unverifiable {
                subject: ReconciliationSubject::Transaction {
                    tx_hash: "c".into(),
                    network: "stellar".into(),
                },
                reason: "old".into(),
            },
            ReconciliationResult::Retryable {
                subject: ReconciliationSubject::Transaction {
                    tx_hash: "d".into(),
                    network: "stellar".into(),
                },
                reason: "later".into(),
            },
        ];
        let report = build_reconciliation_report(&results, "2026-01-01T00:00:00Z");
        assert_eq!(report.version, RECONCILIATION_REPORT_VERSION);
        assert_eq!(report.totals.total, 4);
        assert_eq!(report.totals.ok, 1);
        assert_eq!(report.totals.drifted, 1);
        assert_eq!(report.totals.unverifiable, 1);
        assert_eq!(report.totals.retryable, 1);
        assert_eq!(report.totals.drift_items, 1);
        assert_eq!(report.totals.by_drift_kind.get("under-settled"), Some(&1));
    }

    #[test]
    fn suppress_hook_filters_known_drift() {
        let result = reconcile_channel(
            &[commitment("other", 0, "1")],
            &settlement("c1", "0", "5"),
            Some(&|d, _| d.kind == DriftKind::Channel(ChannelDriftKind::ForeignCommitment)),
        );
        assert!(result.is_ok());
    }
}
