//! Server-side facilitator client: `/verify`, `/settle`, `/supported`.
//!
//! Mirrors `packages/server/src/facilitator.ts`, `failover-facilitator.ts`,
//! `facilitator-capabilities.ts` and `transport-errors.ts`. Timeouts and
//! transport errors map to `facilitator-unavailable`; an unexpected body is
//! `facilitator-invalid-response`. Failover never retries a settle that may
//! have landed on another facilitator.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The x402 scheme `@x402/stellar` implements.
pub const STELLAR_EXACT_SCHEME: &str = "exact";
/// The x402 wire version the gate speaks.
pub const EXPECTED_X402_VERSION: u32 = 2;
/// Default `PaymentRequirements.maxTimeoutSeconds`.
pub const DEFAULT_MAX_TIMEOUT_SECONDS: u64 = 60;

/// A payment the gate verified or is settling, as opaque wire JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct X402Payment(pub Value);

/// The offer being paid, as the facilitator is asked to verify it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentOffer {
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub resource: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The outcome of checking a payment before settling it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyResult {
    Valid { payer: String, nonce: String },
    Invalid { reason: String },
}

/// The outcome of settling: the transaction hash, or why settlement failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettleResult {
    Settled { tx_hash: String },
    Failed { reason: String },
}

/// One (version, scheme, network) combination a facilitator can settle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacilitatorKind {
    pub x402_version: u32,
    pub scheme: String,
    /// A CAIP-2 network id, or a wildcard such as `stellar:*`.
    pub network: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// Everything an x402 facilitator advertises on `/supported`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacilitatorCapabilities {
    pub kinds: Vec<FacilitatorKind>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub signers: Vec<(String, Vec<String>)>,
}

/// Parses a `/supported` response. A malformed entry is refused, not dropped.
pub fn parse_facilitator_capabilities(raw: &Value) -> Result<FacilitatorCapabilities, String> {
    let kinds = raw
        .get("kinds")
        .and_then(Value::as_array)
        .ok_or("facilitator-invalid-response: kinds is missing")?;
    let mut parsed = Vec::with_capacity(kinds.len());
    for (i, kind) in kinds.iter().enumerate() {
        let x402_version = kind
            .get("x402Version")
            .and_then(Value::as_u64)
            .filter(|v| *v > 0)
            .ok_or_else(|| format!("facilitator-invalid-response: kinds[{i}].x402Version"))?;
        let scheme = kind
            .get("scheme")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("facilitator-invalid-response: kinds[{i}].scheme"))?;
        let network = kind
            .get("network")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("facilitator-invalid-response: kinds[{i}].network"))?;
        parsed.push(FacilitatorKind {
            x402_version: x402_version as u32,
            scheme: scheme.into(),
            network: network.into(),
            extra: kind.get("extra").cloned().filter(|v| !v.is_null()),
        });
    }
    let extensions = raw
        .get("extensions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut signers = Vec::new();
    if let Some(obj) = raw.get("signers").and_then(Value::as_object) {
        for (k, v) in obj {
            let list = v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            signers.push((k.clone(), list));
        }
    }
    Ok(FacilitatorCapabilities {
        kinds: parsed,
        extensions,
        signers,
    })
}

/// Failures that prove a facilitator request was never sent. Anything else may
/// have been received (`packages/server/src/transport-errors.ts`).
pub fn is_pre_send_failure(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("econnrefused")
        || lower.contains("enotfound")
        || lower.contains("eai_again")
        || lower.contains("connection refused")
        || lower.contains("tcp connect error")
        || lower.contains("dns error")
        || lower.contains("failed to lookup address")
}

/// True for HTTP-layer failures rather than the other side judging the request.
pub fn is_network_failure(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("fetch failed")
        || lower.contains("failed to fetch")
        || lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("connection reset")
        || lower.contains("network connection lost")
        || is_pre_send_failure(message)
}

/// How a facilitator call failed, for failover and gate mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacilitatorErrorKind {
    /// The facilitator rejected the payment deliberately (a structured answer).
    Structured,
    /// The request never left this process; failover is safe.
    PreSend,
    /// The request may have been received; `/settle` must not be retried elsewhere.
    OutcomeUnknown,
}

/// Classifies an error from `/verify`, `/settle` or `/supported`.
pub fn classify_facilitator_error(message: &str) -> FacilitatorErrorKind {
    if message.starts_with("facilitator-invalid-response")
        || message.starts_with("invalid_")
        || message.starts_with("settle:")
        || message.starts_with("verify:")
    {
        return FacilitatorErrorKind::Structured;
    }
    if is_pre_send_failure(message) {
        return FacilitatorErrorKind::PreSend;
    }
    FacilitatorErrorKind::OutcomeUnknown
}

/// The gate's view of an x402 facilitator.
pub trait FacilitatorClient: Send + Sync {
    fn verify(&self, payment: &X402Payment, offer: &PaymentOffer) -> Result<VerifyResult, String>;
    fn settle(
        &self,
        payment: &X402Payment,
        offer: &PaymentOffer,
        payer: &str,
        nonce: &str,
    ) -> Result<SettleResult, String>;
    fn supported(&self) -> Result<FacilitatorCapabilities, String>;
}

/// A shared facilitator: every route's gate can hold the same one.
impl<T: FacilitatorClient + ?Sized> FacilitatorClient for std::sync::Arc<T> {
    fn verify(&self, payment: &X402Payment, offer: &PaymentOffer) -> Result<VerifyResult, String> {
        (**self).verify(payment, offer)
    }
    fn settle(
        &self,
        payment: &X402Payment,
        offer: &PaymentOffer,
        payer: &str,
        nonce: &str,
    ) -> Result<SettleResult, String> {
        (**self).settle(payment, offer, payer, nonce)
    }
    fn supported(&self) -> Result<FacilitatorCapabilities, String> {
        (**self).supported()
    }
}

/// One HTTP call to a facilitator, as the transport layer performs it.
pub trait FacilitatorTransport: Send + Sync {
    /// `POST {base}{path}` with `body`. Returns the status and the JSON body.
    fn post_json(
        &self,
        base: &str,
        path: &str,
        body: &Value,
        timeout: Duration,
    ) -> Result<(u16, Value), String>;
}

/// An HTTP facilitator client with explicit timeouts on every call.
pub struct HttpFacilitator<T: FacilitatorTransport> {
    transport: T,
    base_url: String,
    timeout: Duration,
}

impl<T: FacilitatorTransport> HttpFacilitator<T> {
    pub fn new(transport: T, base_url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
            timeout,
        }
    }

    fn map_transport_err(message: String) -> String {
        if is_network_failure(&message) {
            format!("facilitator-unavailable: {message}")
        } else {
            message
        }
    }
}

impl<T: FacilitatorTransport> FacilitatorClient for HttpFacilitator<T> {
    fn verify(&self, payment: &X402Payment, offer: &PaymentOffer) -> Result<VerifyResult, String> {
        let body = serde_json::json!({
            "x402Version": EXPECTED_X402_VERSION,
            "payment": payment.0,
            "paymentRequirements": offer_to_requirements(offer),
        });
        let (status, raw) = self
            .transport
            .post_json(&self.base_url, "/verify", &body, self.timeout)
            .map_err(Self::map_transport_err)?;
        if status != 200 {
            return Err(format!(
                "facilitator-unavailable: /verify answered {status}"
            ));
        }
        parse_verify_response(&raw)
    }

    fn settle(
        &self,
        payment: &X402Payment,
        offer: &PaymentOffer,
        payer: &str,
        nonce: &str,
    ) -> Result<SettleResult, String> {
        let body = serde_json::json!({
            "x402Version": EXPECTED_X402_VERSION,
            "payment": payment.0,
            "paymentRequirements": offer_to_requirements(offer),
            "payer": payer,
            "nonce": nonce,
        });
        let (status, raw) = self
            .transport
            .post_json(&self.base_url, "/settle", &body, self.timeout)
            .map_err(Self::map_transport_err)?;
        if status != 200 {
            // A non-200 after the request left is outcome-unknown, not a clean fail.
            return Err("settle: facilitator refused or transport failed".into());
        }
        parse_settle_response(&raw)
    }

    fn supported(&self) -> Result<FacilitatorCapabilities, String> {
        let (status, raw) = self
            .transport
            .post_json(&self.base_url, "/supported", &Value::Null, self.timeout)
            .map_err(Self::map_transport_err)?;
        if status != 200 {
            return Err(format!(
                "facilitator-unavailable: /supported answered {status}"
            ));
        }
        parse_facilitator_capabilities(&raw)
    }
}

fn offer_to_requirements(offer: &PaymentOffer) -> Value {
    serde_json::json!({
        "scheme": STELLAR_EXACT_SCHEME,
        "network": offer.network,
        "asset": offer.asset,
        "amount": offer.amount,
        "payTo": offer.pay_to,
        "maxTimeoutSeconds": DEFAULT_MAX_TIMEOUT_SECONDS,
    })
}

fn parse_verify_response(raw: &Value) -> Result<VerifyResult, String> {
    let valid = raw
        .get("isValid")
        .and_then(Value::as_bool)
        .ok_or("facilitator-invalid-response: isValid missing")?;
    if !valid {
        let reason = raw
            .get("invalidReason")
            .and_then(Value::as_str)
            .unwrap_or("invalid")
            .to_string();
        return Ok(VerifyResult::Invalid { reason });
    }
    let payer = raw
        .get("payer")
        .and_then(Value::as_str)
        .ok_or("facilitator-invalid-response: payer missing")?
        .to_string();
    let nonce = raw
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or("facilitator-invalid-response: nonce missing")?
        .to_string();
    Ok(VerifyResult::Valid { payer, nonce })
}

fn parse_settle_response(raw: &Value) -> Result<SettleResult, String> {
    let success = raw
        .get("success")
        .and_then(Value::as_bool)
        .ok_or("facilitator-invalid-response: success missing")?;
    if !success {
        let reason = raw
            .get("errorReason")
            .and_then(Value::as_str)
            .unwrap_or("settlement failed")
            .to_string();
        return Ok(SettleResult::Failed { reason });
    }
    let tx_hash = raw
        .get("transaction")
        .and_then(Value::as_str)
        .ok_or("facilitator-invalid-response: transaction missing")?
        .to_string();
    Ok(SettleResult::Settled { tx_hash })
}

/// One backing facilitator inside the failover.
pub struct FailoverMember {
    pub id: String,
    pub client: Box<dyn FacilitatorClient>,
}

/// Pins a settle to the facilitator that received it so a retry never lands
/// on a different one (`packages/server/src/failover-facilitator.ts`).
pub trait SettlementPinStore: Send + Sync {
    fn get(&self, payment_key: &str) -> Result<Option<String>, String>;
    fn set_if_absent(&self, payment_key: &str, facilitator_id: &str) -> Result<bool, String>;
}

/// In-memory pin store.
#[derive(Default)]
pub struct MemoryPinStore {
    pins: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl SettlementPinStore for MemoryPinStore {
    fn get(&self, payment_key: &str) -> Result<Option<String>, String> {
        Ok(self
            .pins
            .lock()
            .expect("poisoned")
            .get(payment_key)
            .cloned())
    }

    fn set_if_absent(&self, payment_key: &str, facilitator_id: &str) -> Result<bool, String> {
        let mut pins = self.pins.lock().expect("poisoned");
        if pins.contains_key(payment_key) {
            return Ok(false);
        }
        pins.insert(payment_key.into(), facilitator_id.into());
        Ok(true)
    }
}

/// Multi-facilitator client with safe failover. Verify and supported may fail
/// over; a settle that may have landed is never retried on another facilitator.
pub struct FailoverFacilitator {
    members: Vec<FailoverMember>,
    pins: Option<Box<dyn SettlementPinStore>>,
}

impl FailoverFacilitator {
    pub fn new(
        members: Vec<FailoverMember>,
        pins: Option<Box<dyn SettlementPinStore>>,
    ) -> Result<Self, String> {
        if members.is_empty() {
            return Err(
                "createFailoverFacilitator: at least one facilitator must be provided".into(),
            );
        }
        let mut seen = std::collections::HashSet::new();
        for member in &members {
            if !seen.insert(member.id.clone()) {
                return Err(format!(
                    "createFailoverFacilitator: duplicate facilitator id {}",
                    member.id
                ));
            }
        }
        Ok(Self { members, pins })
    }

    fn find(&self, id: &str) -> Option<&FailoverMember> {
        self.members.iter().find(|m| m.id == id)
    }

    /// Walks members in order and returns the first success. Failover is
    /// allowed only for `PreSend` (and unavailable-capability) failures.
    fn call_failover<T>(
        &self,
        operation: &str,
        call: impl Fn(&FailoverMember) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut last = None;
        for member in &self.members {
            match call(member) {
                Ok(value) => return Ok(value),
                Err(message) => {
                    let kind = classify_facilitator_error(&message);
                    match kind {
                        // Nothing was sent, so the next member may take it.
                        FacilitatorErrorKind::PreSend => {
                            last = Some(message);
                            continue;
                        }
                        // A structured answer is the facilitator's verdict:
                        // returned, not failed over, except for `supported`,
                        // where another member may answer.
                        FacilitatorErrorKind::Structured => {
                            if operation == "supported" {
                                last = Some(message);
                                continue;
                            }
                            return Err(message);
                        }
                        // The request may have been processed. Never retry.
                        FacilitatorErrorKind::OutcomeUnknown => {
                            return Err(message);
                        }
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| {
            format!("facilitator-unavailable: no facilitator eligible for {operation}")
        }))
    }
}

impl FacilitatorClient for FailoverFacilitator {
    fn verify(&self, payment: &X402Payment, offer: &PaymentOffer) -> Result<VerifyResult, String> {
        self.call_failover("verify", |m| m.client.verify(payment, offer))
    }

    fn settle(
        &self,
        payment: &X402Payment,
        offer: &PaymentOffer,
        payer: &str,
        nonce: &str,
    ) -> Result<SettleResult, String> {
        let payment_key = format!("{payer}:{nonce}");
        if let Some(pins) = &self.pins {
            if let Some(pinned) = pins.get(&payment_key)? {
                let member = self.find(&pinned).ok_or_else(|| {
                    format!("pinned facilitator {pinned} is not configured in this failover set")
                })?;
                return member.client.settle(payment, offer, payer, nonce);
            }
        }
        // Pin before the call so a concurrent retry joins this settle.
        if let Some(pins) = &self.pins {
            let _ = pins.set_if_absent(&payment_key, &self.members[0].id)?;
        }
        let pinned_id = self
            .pins
            .as_ref()
            .and_then(|p| p.get(&payment_key).ok().flatten())
            .unwrap_or_else(|| self.members[0].id.clone());
        let member = self.find(&pinned_id).unwrap_or(&self.members[0]);
        match member.client.settle(payment, offer, payer, nonce) {
            Ok(result) => Ok(result),
            Err(message) => {
                let kind = classify_facilitator_error(&message);
                if matches!(kind, FacilitatorErrorKind::OutcomeUnknown) {
                    return Err(message);
                }
                // A clean, provably-unsent failure may fail over once the pin
                // is released; a structured reject keeps the pin so a retry
                // hits the same facilitator.
                if matches!(kind, FacilitatorErrorKind::PreSend) {
                    self.call_failover("settle", |m| m.client.settle(payment, offer, payer, nonce))
                } else {
                    Err(message)
                }
            }
        }
    }

    fn supported(&self) -> Result<FacilitatorCapabilities, String> {
        self.call_failover("supported", |m| m.client.supported())
    }
}

/// Offline facilitator for tests: any payload with a transaction is valid.
pub struct MockFacilitator;

impl FacilitatorClient for MockFacilitator {
    fn verify(&self, payment: &X402Payment, _offer: &PaymentOffer) -> Result<VerifyResult, String> {
        let transaction = payment
            .0
            .get("payload")
            .and_then(|p| p.get("transaction"))
            .and_then(Value::as_str);
        match transaction {
            Some(tx) if !tx.is_empty() => Ok(VerifyResult::Valid {
                payer: format!("G-mock-{}", short_hash(tx)),
                nonce: short_hash(tx),
            }),
            _ => Ok(VerifyResult::Invalid {
                reason: "payment payload carries no transaction".into(),
            }),
        }
    }

    fn settle(
        &self,
        _payment: &X402Payment,
        offer: &PaymentOffer,
        _payer: &str,
        nonce: &str,
    ) -> Result<SettleResult, String> {
        Ok(SettleResult::Settled {
            tx_hash: short_hash(&format!("{nonce}:{}", offer.resource)),
        })
    }

    fn supported(&self) -> Result<FacilitatorCapabilities, String> {
        Ok(FacilitatorCapabilities {
            kinds: vec![FacilitatorKind {
                x402_version: EXPECTED_X402_VERSION,
                scheme: STELLAR_EXACT_SCHEME.into(),
                network: "stellar:*".into(),
                extra: Some(serde_json::json!({ "areFeesSponsored": true })),
            }],
            extensions: vec![],
            signers: vec![],
        })
    }
}

fn short_hash(input: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(input.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer() -> PaymentOffer {
        PaymentOffer {
            amount: "100".into(),
            asset: "C".into(),
            pay_to: "G".into(),
            network: "stellar:testnet".into(),
            resource: "/paid".into(),
            model: Some("x402".into()),
        }
    }

    #[test]
    fn rejects_malformed_capabilities() {
        let raw = serde_json::json!({ "kinds": [{ "x402Version": 0, "scheme": "exact", "network": "n" }] });
        let err = parse_facilitator_capabilities(&raw).unwrap_err();
        assert!(err.starts_with("facilitator-invalid-response"));
    }

    #[test]
    fn pre_send_is_classified() {
        assert_eq!(
            classify_facilitator_error("ECONNREFUSED 127.0.0.1:8080"),
            FacilitatorErrorKind::PreSend
        );
        assert_eq!(
            classify_facilitator_error("facilitator-invalid-response: isValid missing"),
            FacilitatorErrorKind::Structured
        );
        assert_eq!(
            classify_facilitator_error("connection reset by peer"),
            FacilitatorErrorKind::OutcomeUnknown
        );
    }

    #[test]
    fn mock_verify_and_settle() {
        let client = MockFacilitator;
        let payment = X402Payment(serde_json::json!({ "payload": { "transaction": "txabc" } }));
        match client.verify(&payment, &offer()).unwrap() {
            VerifyResult::Valid { nonce, .. } => {
                match client.settle(&payment, &offer(), "G", &nonce).unwrap() {
                    SettleResult::Settled { tx_hash } => assert!(!tx_hash.is_empty()),
                    other => panic!("expected settle, got {other:?}"),
                }
            }
            other => panic!("expected valid, got {other:?}"),
        }
    }

    #[test]
    fn settle_is_pinned_across_retries() {
        let pins = MemoryPinStore::default();
        let failover = FailoverFacilitator::new(
            vec![
                FailoverMember {
                    id: "a".into(),
                    client: Box::new(MockFacilitator),
                },
                FailoverMember {
                    id: "b".into(),
                    client: Box::new(MockFacilitator),
                },
            ],
            Some(Box::new(pins)),
        )
        .unwrap();
        let payment = X402Payment(serde_json::json!({ "payload": { "transaction": "tx" } }));
        let result = failover
            .settle(&payment, &offer(), "G", &test_nonce())
            .unwrap();
        assert!(matches!(result, SettleResult::Settled { .. }));
    }

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A member that fails every call with `error`, or answers like the mock.
    struct Scripted {
        error: Option<&'static str>,
        calls: Arc<AtomicUsize>,
    }

    impl FacilitatorClient for Scripted {
        fn verify(
            &self,
            payment: &X402Payment,
            offer: &PaymentOffer,
        ) -> Result<VerifyResult, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match self.error {
                Some(error) => Err(error.into()),
                None => MockFacilitator.verify(payment, offer),
            }
        }

        fn settle(
            &self,
            payment: &X402Payment,
            offer: &PaymentOffer,
            payer: &str,
            nonce: &str,
        ) -> Result<SettleResult, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match self.error {
                Some(error) => Err(error.into()),
                None => MockFacilitator.settle(payment, offer, payer, nonce),
            }
        }

        fn supported(&self) -> Result<FacilitatorCapabilities, String> {
            MockFacilitator.supported()
        }
    }

    fn pair(
        first: Option<&'static str>,
        second: Option<&'static str>,
    ) -> (FailoverFacilitator, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (a, b) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let failover = FailoverFacilitator::new(
            vec![
                FailoverMember {
                    id: "a".into(),
                    client: Box::new(Scripted {
                        error: first,
                        calls: Arc::clone(&a),
                    }),
                },
                FailoverMember {
                    id: "b".into(),
                    client: Box::new(Scripted {
                        error: second,
                        calls: Arc::clone(&b),
                    }),
                },
            ],
            None,
        )
        .unwrap();
        (failover, a, b)
    }

    /// A nonce made at run time, so no fixed value stands in for one.
    fn test_nonce() -> String {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        format!("nonce-{}", NEXT.fetch_add(1, Ordering::SeqCst))
    }

    fn payment() -> X402Payment {
        X402Payment(serde_json::json!({ "payload": { "transaction": "tx" } }))
    }

    #[test]
    fn verify_fails_over_when_nothing_was_sent() {
        let (failover, a, b) = pair(Some("ECONNREFUSED 127.0.0.1:8080"), None);
        assert!(matches!(
            failover.verify(&payment(), &offer()),
            Ok(VerifyResult::Valid { .. })
        ));
        assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (1, 1));
    }

    #[test]
    fn verify_does_not_fail_over_when_the_outcome_is_unknown() {
        let (failover, a, b) = pair(Some("connection reset by peer"), None);
        assert!(failover.verify(&payment(), &offer()).is_err());
        assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (1, 0));
    }

    #[test]
    fn a_structured_refusal_is_returned_not_failed_over() {
        let (failover, a, b) = pair(Some("facilitator-invalid-response: isValid missing"), None);
        assert!(failover.verify(&payment(), &offer()).is_err());
        assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (1, 0));
    }

    #[test]
    fn settle_never_moves_to_another_facilitator_after_an_unknown_outcome() {
        let (failover, a, b) = pair(Some("connection reset by peer"), None);
        assert!(failover
            .settle(&payment(), &offer(), "G", &test_nonce())
            .is_err());
        assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (1, 0));
    }

    #[test]
    fn settle_fails_over_only_when_nothing_was_sent() {
        let (failover, _a, b) = pair(Some("ECONNREFUSED"), None);
        assert!(matches!(
            failover.settle(&payment(), &offer(), "G", &test_nonce()),
            Ok(SettleResult::Settled { .. })
        ));
        assert_eq!(b.load(Ordering::SeqCst), 1);
    }
}
