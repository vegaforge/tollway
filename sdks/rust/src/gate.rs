//! Framework-agnostic paywall gate: challenge, verify, settle, cache, receipt.
//!
//! Mirrors `packages/server/src/gate.ts` and friends. Takes a neutral request
//! and returns either a pass-through decision with a receipt, or a response
//! to send. The settlement cache and in-flight locks sit behind the interfaces
//! in [`crate::cache`]; #446 adds Redis and Postgres backends.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::cache::{SettlementCache, SettlementEntry};
use crate::facilitator::{
    FacilitatorClient, PaymentOffer, SettleResult, VerifyResult, X402Payment,
};
use crate::gate_errors::{GateErrorCode, GateRejection};

/// A framework-neutral request.
#[derive(Debug, Clone)]
pub struct TollwayRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

/// A response the adapter sends back to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Pass-through: the paid request may run; the receipt is attached.
#[derive(Debug, Clone)]
pub struct PassThrough {
    pub receipt: Value,
    pub receipt_header: String,
}

/// What the gate decided for one request.
#[derive(Debug, Clone)]
pub enum GateOutcome {
    /// No payment required (unpaid route or open access).
    Allowed,
    /// Payment verified and settled; the route may run.
    Settled(PassThrough),
    /// A 402 challenge or an error the adapter must send.
    Rejected(Box<GateResponse>),
}

/// One payment option on the paywall.
#[derive(Debug, Clone)]
pub struct PaymentOption {
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub max_timeout_seconds: Option<u64>,
}

/// Paywall configuration (single-option shape; `accepts` becomes several options).
#[derive(Debug, Clone)]
pub struct PaywallConfig {
    pub resource: String,
    pub options: Vec<PaymentOption>,
    /// Receipt version: 1 by default, 2 when configured.
    pub receipt_v2: bool,
}

/// Signs a receipt body and returns the signed receipt:
/// `{ "receipt": body, "signature": { "keyId", "algorithm", "value" } }`.
///
/// The gate never issues a receipt without one. The signer must return the
/// body it was given unchanged; the gate refuses a receipt whose body differs.
pub trait ReceiptSigner: Send + Sync {
    fn sign(&self, body: &Value) -> Result<Value, String>;
}

/// Deps the gate needs. Cache and facilitator are shared across processes
/// when backed by Redis/Postgres (#446).
pub struct PaywallDeps<C: SettlementCache, F: FacilitatorClient> {
    pub cache: C,
    pub facilitator: F,
    pub signer: Box<dyn ReceiptSigner>,
}

/// In-flight map: concurrent retries of one payment settle once.
#[derive(Default)]
pub struct InFlight {
    map: Mutex<HashMap<String, Instant>>,
}

impl InFlight {
    pub fn new() -> Self {
        Self::default()
    }

    /// `true` when this caller now owns the in-flight slot.
    pub fn try_begin(&self, key: &str) -> bool {
        let mut map = self.map.lock().expect("poisoned");
        if map.contains_key(key) {
            return false;
        }
        map.insert(key.to_string(), Instant::now());
        true
    }

    pub fn end(&self, key: &str) {
        self.map.lock().expect("poisoned").remove(key);
    }
}

fn header<'a>(req: &'a TollwayRequest, name: &str) -> Option<&'a str> {
    let lower = name.to_ascii_lowercase();
    req.headers
        .iter()
        .find(|(k, _)| k.to_ascii_lowercase() == lower)
        .map(|(_, v)| v.as_str())
}

fn challenge_body(config: &PaywallConfig) -> Value {
    let accepts: Vec<Value> = config
        .options
        .iter()
        .map(|opt| {
            json!({
                "scheme": crate::facilitator::STELLAR_EXACT_SCHEME,
                "network": opt.network,
                "asset": opt.asset,
                "amount": opt.amount,
                "payTo": opt.pay_to,
                "maxTimeoutSeconds": opt.max_timeout_seconds
                    .unwrap_or(crate::facilitator::DEFAULT_MAX_TIMEOUT_SECONDS),
            })
        })
        .collect();
    json!({
        "x402Version": 2,
        "error": "payment-required",
        "resource": config.resource,
        "accepts": accepts,
        "extensions": {
            "paymentIdentifier": { "required": false }
        }
    })
}

/// Builds the 402 challenge. The bytes match the TS gate for the same config
/// (resource + accepts + x402Version 2).
pub fn payment_required(config: &PaywallConfig) -> GateResponse {
    let body = serde_json::to_vec(&challenge_body(config)).unwrap_or_default();
    GateResponse {
        status: 402,
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("payment-required".into(), base64_standard(&body)),
        ],
        body,
    }
}

fn base64_standard(bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    STANDARD.encode(bytes)
}

fn reject(code: GateErrorCode, reason: impl Into<String>) -> GateOutcome {
    let rejection = GateRejection::new(code, reason);
    let rendered = rejection.render();
    let body = serde_json::to_vec(&rendered.body).unwrap_or_default();
    let mut headers: Vec<(String, String)> = rendered.headers;
    headers.push(("content-type".into(), "application/json".into()));
    GateOutcome::Rejected(Box::new(GateResponse {
        status: rendered.status,
        headers,
        body,
    }))
}

/// Settlement cache key from the signed payment's envelope digest / nonce.
pub fn envelope_cache_key(model: &str, nonce: &str) -> String {
    format!("{model}:{nonce}")
}

/// Cache key from the payment-identifier extension (payer-scoped).
/// Mirrors `paymentIdentifierKey` in `payment-identifier.ts`.
pub fn payment_identifier_key(model: &str, payer: &str, id: &str) -> String {
    format!("{model}:payment-id:{payer}:{id}")
}

/// Reads the client's payment-identifier id from a decoded payment.
pub fn read_payment_identifier(payment: &Value, required: bool) -> Result<Option<String>, String> {
    let extensions = payment.get("extensions");
    let entry = extensions.and_then(|e| e.get("paymentIdentifier"));
    match entry {
        None | Some(Value::Null) if !required => Ok(None),
        None | Some(Value::Null) => Err("invalid-payment-identifier: required but missing".into()),
        Some(entry) => {
            let id = entry
                .get("info")
                .and_then(|i| i.get("id"))
                .and_then(Value::as_str);
            match id {
                Some(id) if !id.is_empty() => Ok(Some(id.to_string())),
                Some(_) => Err("invalid-payment-identifier: empty id".into()),
                None if required => Err("invalid-payment-identifier: missing id".into()),
                None => Ok(None),
            }
        }
    }
}

/// A paywall gate for one paid resource.
pub struct PaywallGate<C: SettlementCache, F: FacilitatorClient> {
    pub config: PaywallConfig,
    pub deps: PaywallDeps<C, F>,
    pub in_flight: InFlight,
    /// Cross-process lock TTL. Default 30s, matching the TS gate.
    pub lock_ttl: Duration,
}

impl<C: SettlementCache, F: FacilitatorClient> PaywallGate<C, F> {
    pub fn new(config: PaywallConfig, deps: PaywallDeps<C, F>) -> Result<Self, String> {
        if config.options.is_empty() {
            return Err("createPaywall needs at least one payment option".into());
        }
        if config.receipt_v2 {
            return Err(
                "receipt v2 is not supported yet: it needs the offer hash and the request method"
                    .into(),
            );
        }
        for (i, opt) in config.options.iter().enumerate() {
            if !opt.amount.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "payment option {} amount must be a non-negative integer string",
                    i + 1
                ));
            }
        }
        Ok(Self {
            config,
            deps,
            in_flight: InFlight::new(),
            lock_ttl: Duration::from_millis(30_000),
        })
    }

    fn offer_for(&self, index: usize) -> PaymentOffer {
        let opt = &self.config.options[index];
        PaymentOffer {
            amount: opt.amount.clone(),
            asset: opt.asset.clone(),
            pay_to: opt.pay_to.clone(),
            network: opt.network.clone(),
            resource: self.config.resource.clone(),
            model: Some("x402".into()),
        }
    }

    /// The gate entry point: unpaid requests get a 402; paid ones verify,
    /// settle once, cache the receipt and return it.
    pub fn handle(&self, request: &TollwayRequest) -> GateOutcome {
        // Unpaid path is not in this module's scope beyond the challenge.
        let payment_sig = match header(request, "payment-signature") {
            Some(sig) if !sig.is_empty() => sig.to_string(),
            _ => return payment_required(&self.config).into(),
        };
        let payment: Value = match decode_b64_json(&payment_sig) {
            Ok(v) => v,
            Err(_) => {
                return reject(
                    GateErrorCode::PaymentMalformed,
                    "PAYMENT-SIGNATURE could not be read as an x402 V2 payment",
                )
            }
        };
        let payment = X402Payment(payment);

        // The key comes from the signed payment itself, never from a field the
        // payer declares. Replaying the identical signed payment is a replay of
        // that payment and gets its own receipt back; a payment that merely
        // claims someone else's nonce reaches the facilitator like any other.
        let cache_key = signed_payment_key(&payment_sig);
        let offer = self.offer_for(0);
        if let Ok(Some(entry)) = self.deps.cache.get(&cache_key) {
            return self.serve_cached(entry, request, &offer);
        }

        // In-flight deduplication: concurrent retries of one payment settle once.
        if !self.in_flight.try_begin(&cache_key) {
            return reject(
                GateErrorCode::SettlementInProgress,
                "the same payment is being settled right now",
            );
        }

        let outcome = self.settle_once(request, &payment, &cache_key, &payment_sig);
        self.in_flight.end(&cache_key);
        outcome
    }

    fn settle_once(
        &self,
        request: &TollwayRequest,
        payment: &X402Payment,
        cache_key: &str,
        _payment_sig: &str,
    ) -> GateOutcome {
        let offer = self.offer_for(0);

        // Owner lock when the cache provides one (Redis/Postgres backends).
        let lock = match self.deps.cache.acquire(cache_key, self.lock_ttl) {
            Ok(lock) => lock,
            Err(_) => {
                return reject(
                    GateErrorCode::FacilitatorUnavailable,
                    "could not take the settlement lock",
                )
            }
        };
        if lock.is_none() {
            return reject(
                GateErrorCode::SettlementInProgress,
                "another process is settling this payment",
            );
        }
        let lock = lock.expect("checked");

        let verified = match self.deps.facilitator.verify(payment, &offer) {
            Ok(v) => v,
            Err(message) => {
                let _ = self.deps.cache.release(cache_key, &lock);
                if message.contains("facilitator-invalid-response") {
                    return reject(GateErrorCode::FacilitatorInvalidResponse, message);
                }
                return reject(GateErrorCode::FacilitatorUnavailable, message);
            }
        };

        let (payer, nonce) = match verified {
            VerifyResult::Valid { payer, nonce } => (payer, nonce),
            VerifyResult::Invalid { reason } => {
                let _ = self.deps.cache.release(cache_key, &lock);
                return reject(GateErrorCode::PaymentInvalid, reason);
            }
        };

        // The nonce the facilitator returned is the verified one. A payment
        // already settled under it is served from the cache, bound to this offer.
        if let Ok(Some(entry)) = self.deps.cache.get(&envelope_cache_key("x402", &nonce)) {
            let _ = self.deps.cache.release(cache_key, &lock);
            return self.serve_cached(entry, request, &offer);
        }

        // Second cache key: payment-identifier, scoped to the verified payer.
        if let Ok(Some(id)) = read_payment_identifier(&payment.0, false) {
            let id_key = payment_identifier_key("x402", &payer, &id);
            if let Ok(Some(entry)) = self.deps.cache.get(&id_key) {
                let _ = self.deps.cache.release(cache_key, &lock);
                return self.serve_cached(entry, request, &offer);
            }
        }

        match self
            .deps
            .facilitator
            .settle(payment, &offer, &payer, &nonce)
        {
            Ok(SettleResult::Settled { tx_hash }) => {
                let receipt = match self.issue_receipt(&offer, &payer, &nonce, &tx_hash) {
                    Ok(receipt) => receipt,
                    Err(message) => {
                        let _ = self.deps.cache.release(cache_key, &lock);
                        return reject(GateErrorCode::SettlementFailed, message);
                    }
                };
                let entry = SettlementEntry {
                    receipt: receipt.clone(),
                    method: Some(request.method.to_uppercase()),
                };
                let mut keys = vec![envelope_cache_key("x402", &nonce), cache_key.to_string()];
                if let Ok(Some(id)) = read_payment_identifier(&payment.0, false) {
                    keys.push(payment_identifier_key("x402", &payer, &id));
                }
                if self.deps.cache.set_many(&keys, &entry).is_err() {
                    let _ = self.deps.cache.set(&keys[0], &entry);
                }
                let _ = self.deps.cache.release(cache_key, &lock);
                GateOutcome::Settled(PassThrough {
                    receipt,
                    receipt_header: "TOLLWAY-RECEIPT".into(),
                })
            }
            Ok(SettleResult::Failed { reason }) => {
                let _ = self.deps.cache.release(cache_key, &lock);
                reject(GateErrorCode::SettlementFailed, reason)
            }
            Err(message) => {
                let _ = self.deps.cache.release(cache_key, &lock);
                if message.contains("facilitator-invalid-response") {
                    reject(GateErrorCode::FacilitatorInvalidResponse, message)
                } else {
                    reject(GateErrorCode::FacilitatorUnavailable, message)
                }
            }
        }
    }

    /// Serves a receipt from the cache, but only to the offer and method it
    /// was issued for. One payment must not unlock another resource, price,
    /// payee, network or method.
    fn serve_cached(
        &self,
        entry: SettlementEntry,
        request: &TollwayRequest,
        offer: &PaymentOffer,
    ) -> GateOutcome {
        let mismatch = |why: &str| {
            reject(
                GateErrorCode::OfferMismatch,
                format!("this payment already settled for another {why}"),
            )
        };
        match entry.method.as_deref() {
            Some(method) if method == request.method.to_uppercase() => {}
            Some(_) => return mismatch("method"),
            None => return mismatch("method"),
        }
        if let Some(field) = binding_mismatch(&entry.receipt, offer) {
            return mismatch(field);
        }
        GateOutcome::Settled(PassThrough {
            receipt: entry.receipt,
            receipt_header: "TOLLWAY-RECEIPT".into(),
        })
    }

    /// Builds a v1 receipt body, has the signer sign it, and checks what comes
    /// back: the same body, and a signature with all three fields.
    fn issue_receipt(
        &self,
        offer: &PaymentOffer,
        payer: &str,
        nonce: &str,
        tx_hash: &str,
    ) -> Result<Value, String> {
        let network = match offer.network.as_str() {
            "stellar:testnet" | "testnet" => "testnet",
            "stellar:pubnet" | "mainnet" => "mainnet",
            other => return Err(format!("cannot issue a receipt for network {other:?}")),
        };
        let body = json!({
            "version": 1,
            "id": nonce,
            "payer": payer,
            "payee": offer.pay_to,
            "amount": offer.amount,
            "asset": offer.asset,
            "resource": offer.resource,
            "model": "x402",
            "settlement": { "kind": "transaction", "txHash": tx_hash },
            "network": network,
            "issuedAt": iso_now(),
        });
        let signed = self.deps.signer.sign(&body)?;
        if signed.get("receipt") != Some(&body) {
            return Err("the receipt signer changed the receipt body it was asked to sign".into());
        }
        let signature = signed
            .get("signature")
            .and_then(Value::as_object)
            .ok_or("the receipt signer returned no signature object")?;
        for field in ["keyId", "algorithm", "value"] {
            let ok = signature
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty());
            if !ok {
                return Err(format!("the receipt signature has no {field}"));
            }
        }
        Ok(signed)
    }
}

/// The cache key for one signed payment: a digest of the `PAYMENT-SIGNATURE`
/// header value, which is the signed payment's bytes.
pub fn signed_payment_key(payment_signature: &str) -> String {
    let digest = Sha256::digest(payment_signature.trim().as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("x402:sig:{hex}")
}

/// The first field of a cached receipt that differs from `offer`, if any.
fn binding_mismatch(receipt: &Value, offer: &PaymentOffer) -> Option<&'static str> {
    let body = receipt.get("receipt")?;
    let network = match offer.network.as_str() {
        "stellar:testnet" | "testnet" => "testnet",
        "stellar:pubnet" | "mainnet" => "mainnet",
        _ => return Some("network"),
    };
    let checks: [(&'static str, &str); 5] = [
        ("resource", &offer.resource),
        ("amount", &offer.amount),
        ("asset", &offer.asset),
        ("payee", &offer.pay_to),
        ("network", network),
    ];
    for (field, expected) in checks {
        if body.get(field).and_then(Value::as_str) != Some(expected) {
            return Some(field);
        }
    }
    None
}

/// The current time as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub(crate) fn iso_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60,
        now.subsec_millis()
    )
}

impl From<GateResponse> for GateOutcome {
    fn from(response: GateResponse) -> Self {
        GateOutcome::Rejected(Box::new(response))
    }
}

fn decode_b64_json(encoded: &str) -> Result<Value, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let bytes = STANDARD
        .decode(encoded.trim())
        .map_err(|e| format!("payment-malformed: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("payment-malformed: {e}"))
}

/// Resolves a paywall's payment options and checks them at construction time.
/// Mirrors `resolvePaymentOptions` in `payment-options.ts`.
pub fn resolve_payment_options(options: &[PaymentOption]) -> Result<Vec<PaymentOption>, String> {
    if options.is_empty() {
        return Err("accepts must list at least one payment option".into());
    }
    for (i, option) in options.iter().enumerate() {
        if !option.amount.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "payment option {} amount must be a non-negative integer string in the asset's smallest unit",
                i + 1
            ));
        }
    }
    Ok(options.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::InMemorySettlementCache;
    use crate::facilitator::{FacilitatorCapabilities, MockFacilitator};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Signs by wrapping the body with a fixed key id. The real Ed25519 signer
    /// over canonical JSON is a follow-up; the gate only needs the shape.
    struct StubSigner;

    impl ReceiptSigner for StubSigner {
        fn sign(&self, body: &Value) -> Result<Value, String> {
            Ok(json!({
                "receipt": body,
                "signature": { "keyId": "test-key", "algorithm": "Ed25519", "value": "c2ln" }
            }))
        }
    }

    struct TamperingSigner;

    impl ReceiptSigner for TamperingSigner {
        fn sign(&self, body: &Value) -> Result<Value, String> {
            let mut changed = body.clone();
            changed["amount"] = json!("1");
            StubSigner.sign(&changed)
        }
    }

    struct UnsignedSigner;

    impl ReceiptSigner for UnsignedSigner {
        fn sign(&self, body: &Value) -> Result<Value, String> {
            Ok(json!({ "receipt": body, "signature": { "kind": 1 } }))
        }
    }

    /// A facilitator that counts calls, can reject every payment, and can be slow.
    #[derive(Clone, Default)]
    struct Counting {
        reject: bool,
        settle_delay_ms: u64,
        verifies: Arc<AtomicUsize>,
        settles: Arc<AtomicUsize>,
    }

    impl FacilitatorClient for Counting {
        fn verify(
            &self,
            payment: &X402Payment,
            offer: &PaymentOffer,
        ) -> Result<VerifyResult, String> {
            self.verifies.fetch_add(1, Ordering::SeqCst);
            if self.reject {
                return Ok(VerifyResult::Invalid {
                    reason: "not signed".into(),
                });
            }
            MockFacilitator.verify(payment, offer)
        }

        fn settle(
            &self,
            payment: &X402Payment,
            offer: &PaymentOffer,
            payer: &str,
            nonce: &str,
        ) -> Result<SettleResult, String> {
            self.settles.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(self.settle_delay_ms));
            MockFacilitator.settle(payment, offer, payer, nonce)
        }

        fn supported(&self) -> Result<FacilitatorCapabilities, String> {
            MockFacilitator.supported()
        }
    }

    fn config() -> PaywallConfig {
        PaywallConfig {
            resource: "/paid".into(),
            options: vec![PaymentOption {
                amount: "100".into(),
                asset: "C".into(),
                pay_to: "G".into(),
                network: "stellar:testnet".into(),
                max_timeout_seconds: None,
            }],
            receipt_v2: false,
        }
    }

    fn gate_with(
        facilitator: Counting,
        signer: Box<dyn ReceiptSigner>,
    ) -> PaywallGate<InMemorySettlementCache, Counting> {
        PaywallGate::new(
            config(),
            PaywallDeps {
                cache: InMemorySettlementCache::with_defaults(),
                facilitator,
                signer,
            },
        )
        .unwrap()
    }

    fn gate() -> PaywallGate<InMemorySettlementCache, Counting> {
        gate_with(Counting::default(), Box::new(StubSigner))
    }

    fn request(method: &str, payload: Value) -> TollwayRequest {
        let payment = json!({ "x402Version": 2, "payload": payload, "accepted": {} });
        let encoded = {
            use base64::{engine::general_purpose::STANDARD, Engine};
            STANDARD.encode(payment.to_string())
        };
        TollwayRequest {
            method: method.into(),
            url: "/paid".into(),
            headers: vec![("payment-signature".into(), encoded)],
            body: None,
        }
    }

    fn paid_request() -> TollwayRequest {
        request("GET", json!({ "transaction": "tx123" }))
    }

    fn rejected_status(outcome: GateOutcome) -> u16 {
        match outcome {
            GateOutcome::Rejected(resp) => resp.status,
            other => panic!("expected a rejection, got {other:?}"),
        }
    }

    fn settled(outcome: GateOutcome) -> PassThrough {
        match outcome {
            GateOutcome::Settled(pass) => pass,
            other => panic!("expected a settlement, got {other:?}"),
        }
    }

    #[test]
    fn unpaid_request_gets_402_with_the_challenge_in_a_header() {
        let gate = gate();
        let outcome = gate.handle(&TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![],
            body: None,
        });
        match outcome {
            GateOutcome::Rejected(resp) => {
                assert_eq!(resp.status, 402);
                assert!(resp.headers.iter().any(|(k, _)| k == "payment-required"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_paid_request_gets_a_signed_v1_receipt() {
        let pass = settled(gate().handle(&paid_request()));
        assert_eq!(pass.receipt_header, "TOLLWAY-RECEIPT");
        let body = &pass.receipt["receipt"];
        assert_eq!(body["version"], 1);
        assert_eq!(body["amount"], "100");
        assert_eq!(body["resource"], "/paid");
        assert_eq!(body["network"], "testnet");
        assert_eq!(body["settlement"]["kind"], "transaction");
        assert_eq!(pass.receipt["signature"]["keyId"], "test-key");
        let issued = body["issuedAt"].as_str().unwrap();
        assert_eq!(issued.len(), 24, "{issued}");
        assert!(issued.ends_with('Z') && issued.as_bytes()[10] == b'T');
        assert!(issued.starts_with("20"), "{issued}");
    }

    #[test]
    fn replaying_the_identical_signed_payment_settles_once() {
        let counting = Counting::default();
        let gate = gate_with(counting.clone(), Box::new(StubSigner));
        let first = settled(gate.handle(&paid_request()));
        let second = settled(gate.handle(&paid_request()));
        assert_eq!(first.receipt, second.receipt);
        assert_eq!(counting.settles.load(Ordering::SeqCst), 1);
        // The retry was answered from the cache, before the facilitator.
        assert_eq!(counting.verifies.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn payments_that_declare_no_nonce_do_not_share_a_key() {
        let counting = Counting::default();
        let gate = gate_with(counting.clone(), Box::new(StubSigner));
        settled(gate.handle(&request("GET", json!({ "transaction": "tx-a" }))));
        settled(gate.handle(&request("GET", json!({ "transaction": "tx-b" }))));
        assert_eq!(counting.settles.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_declared_nonce_does_not_skip_verification() {
        // Someone else's settled payment sits in the cache under "victim". A
        // request that only claims that nonce, with a payment the facilitator
        // rejects, must not be served from it.
        let counting = Counting {
            reject: true,
            ..Counting::default()
        };
        let gate = gate_with(counting.clone(), Box::new(StubSigner));
        let victim = SettlementEntry {
            receipt: json!({ "receipt": { "resource": "/paid", "amount": "100", "asset": "C",
                "payee": "G", "network": "testnet" }, "signature": { "keyId": "k" } }),
            method: Some("GET".into()),
        };
        gate.deps.cache.set("x402:victim", &victim).unwrap();
        let outcome = gate.handle(&request(
            "GET",
            json!({ "transaction": "tx-forged", "nonce": "victim" }),
        ));
        assert_eq!(rejected_status(outcome), 402);
        assert_eq!(counting.verifies.load(Ordering::SeqCst), 1);
        assert_eq!(counting.settles.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_cached_receipt_for_another_resource_is_a_409() {
        let gate = gate();
        let nonce = match MockFacilitator
            .verify(
                &X402Payment(json!({ "payload": { "transaction": "tx123" } })),
                &gate.offer_for(0),
            )
            .unwrap()
        {
            VerifyResult::Valid { nonce, .. } => nonce,
            other => panic!("{other:?}"),
        };
        let other = SettlementEntry {
            receipt: json!({ "receipt": { "resource": "/other", "amount": "100", "asset": "C",
                "payee": "G", "network": "testnet" }, "signature": { "keyId": "k" } }),
            method: Some("GET".into()),
        };
        gate.deps
            .cache
            .set(&envelope_cache_key("x402", &nonce), &other)
            .unwrap();
        assert_eq!(rejected_status(gate.handle(&paid_request())), 409);
    }

    #[test]
    fn a_settled_payment_is_not_served_for_another_method() {
        let gate = gate();
        settled(gate.handle(&paid_request()));
        let post = request("POST", json!({ "transaction": "tx123" }));
        assert_eq!(rejected_status(gate.handle(&post)), 409);
    }

    #[test]
    fn concurrent_retries_of_one_payment_settle_once() {
        let counting = Counting {
            settle_delay_ms: 150,
            ..Counting::default()
        };
        let gate = Arc::new(gate_with(counting.clone(), Box::new(StubSigner)));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let gate = Arc::clone(&gate);
                std::thread::spawn(move || gate.handle(&paid_request()))
            })
            .collect();
        let outcomes: Vec<GateOutcome> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(counting.settles.load(Ordering::SeqCst), 1);
        let settlements = outcomes
            .iter()
            .filter(|o| matches!(o, GateOutcome::Settled(_)))
            .count();
        assert!(settlements >= 1);
        for outcome in outcomes {
            if let GateOutcome::Rejected(resp) = outcome {
                assert_eq!(
                    resp.status, 409,
                    "a loser is told the payment is in progress"
                );
            }
        }
    }

    #[test]
    fn a_signer_that_changes_the_body_is_refused() {
        let gate = gate_with(Counting::default(), Box::new(TamperingSigner));
        assert!(matches!(
            gate.handle(&paid_request()),
            GateOutcome::Rejected(_)
        ));
    }

    #[test]
    fn a_receipt_without_a_real_signature_is_never_issued() {
        let gate = gate_with(Counting::default(), Box::new(UnsignedSigner));
        assert!(matches!(
            gate.handle(&paid_request()),
            GateOutcome::Rejected(_)
        ));
    }

    #[test]
    fn receipt_v2_is_refused_until_it_is_built() {
        let mut config = config();
        config.receipt_v2 = true;
        let built = PaywallGate::new(
            config,
            PaywallDeps {
                cache: InMemorySettlementCache::with_defaults(),
                facilitator: Counting::default(),
                signer: Box::new(StubSigner),
            },
        );
        assert!(built.is_err());
    }

    #[test]
    fn an_option_with_a_bad_amount_is_refused() {
        let mut config = config();
        config.options[0].amount = "1.5".into();
        let built = PaywallGate::new(
            config,
            PaywallDeps {
                cache: InMemorySettlementCache::with_defaults(),
                facilitator: Counting::default(),
                signer: Box::new(StubSigner),
            },
        );
        assert!(built.is_err());
    }

    #[test]
    fn the_signed_payment_key_is_stable_and_differs_per_payment() {
        assert_eq!(signed_payment_key("abc"), signed_payment_key(" abc\n"));
        assert_ne!(signed_payment_key("abc"), signed_payment_key("abd"));
        assert!(signed_payment_key("abc").starts_with("x402:sig:"));
    }

    #[test]
    fn payment_identifier_key_is_payer_scoped() {
        assert_eq!(
            payment_identifier_key("x402", "G", "id1"),
            "x402:payment-id:G:id1"
        );
    }

    #[test]
    fn malformed_payment_is_rejected() {
        let outcome = gate().handle(&TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![("payment-signature".into(), "!!!".into())],
            body: None,
        });
        assert_eq!(rejected_status(outcome), 400);
    }

    #[test]
    fn in_flight_blocks_concurrent_same_payment() {
        let flight = InFlight::new();
        assert!(flight.try_begin("k"));
        assert!(!flight.try_begin("k"));
        flight.end("k");
        assert!(flight.try_begin("k"));
    }
}
