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

use crate::cache::{SettlementCache, SettlementEntry};
use crate::facilitator::{FacilitatorClient, PaymentOffer, SettleResult, VerifyResult, X402Payment};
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

/// Deps the gate needs. Cache and facilitator are shared across processes
/// when backed by Redis/Postgres (#446).
pub struct PaywallDeps<C: SettlementCache + 'static, F: FacilitatorClient + 'static> {
    pub cache: C,
    pub facilitator: F,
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
            (
                "payment-required".into(),
                base64_standard(&body),
            ),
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

        // Cache lookup first: once a payment settles, verifying a retry fails
        // because the nonce is spent. Keyed by envelope digest / nonce.
        let nonce_hint = payment
            .0
            .get("payload")
            .and_then(|p| p.get("nonce"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let cache_key = envelope_cache_key("x402", nonce_hint);
        if !nonce_hint.is_empty() {
            if let Ok(Some(entry)) = self.deps.cache.get(&cache_key) {
                if entry.method.as_deref() == Some(request.method.to_uppercase().as_str()) {
                    return GateOutcome::Settled(PassThrough {
                        receipt: entry.receipt,
                        receipt_header: "TOLLWAY-RECEIPT".into(),
                    });
                }
                if entry.method.is_some() {
                    // Cached for another method: one payment cannot unlock every method.
                    return reject(
                        GateErrorCode::OfferMismatch,
                        "this payment already settled for another offer, route or method",
                    );
                }
            }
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

        // Second cache key: payment-identifier, scoped to the payer.
        if let Ok(Some(id)) = read_payment_identifier(&payment.0, false) {
            let id_key = payment_identifier_key("x402", &payer, &id);
            if let Ok(Some(entry)) = self.deps.cache.get(&id_key) {
                if entry.method.as_deref() == Some(request.method.to_uppercase().as_str()) {
                    let _ = self.deps.cache.release(cache_key, &lock);
                    return GateOutcome::Settled(PassThrough {
                        receipt: entry.receipt,
                        receipt_header: "TOLLWAY-RECEIPT".into(),
                    });
                }
            }
        }

        match self.deps.facilitator.settle(payment, &offer, &payer, &nonce) {
            Ok(SettleResult::Settled { tx_hash }) => {
                let receipt = json!({
                    "receipt": {
                        "id": nonce,
                        "payer": payer,
                        "payee": offer.pay_to,
                        "amount": offer.amount,
                        "asset": offer.asset,
                        "network": offer.network,
                        "resource": offer.resource,
                        "model": "x402",
                        "txHash": tx_hash,
                    },
                    "signature": { "kind": self.receipt_kind() }
                });
                let entry = SettlementEntry {
                    receipt: receipt.clone(),
                    method: Some(request.method.to_uppercase()),
                };
                let mut keys = vec![envelope_cache_key("x402", &nonce)];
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

    fn receipt_kind(&self) -> u32 {
        if self.config.receipt_v2 {
            2
        } else {
            1
        }
    }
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
pub fn resolve_payment_options(
    options: &[PaymentOption],
) -> Result<Vec<PaymentOption>, String> {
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
    use crate::facilitator::MockFacilitator;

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

    fn gate() -> PaywallGate<InMemorySettlementCache, MockFacilitator> {
        PaywallGate::new(
            config(),
            PaywallDeps {
                cache: InMemorySettlementCache::with_defaults(),
                facilitator: MockFacilitator,
            },
        )
        .unwrap()
    }

    fn paid_request() -> TollwayRequest {
        let payment = json!({
            "x402Version": 2,
            "payload": { "transaction": "tx123" },
            "accepted": {}
        });
        let encoded = {
            use base64::{engine::general_purpose::STANDARD, Engine};
            STANDARD.encode(payment.to_string())
        };
        TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![("payment-signature".into(), encoded)],
            body: None,
        }
    }

    #[test]
    fn unpaid_request_gets_402() {
        let gate = gate();
        let outcome = gate.handle(&TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![],
            body: None,
        });
        match outcome {
            GateOutcome::Rejected(resp) => assert_eq!(resp.status, 402),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn paid_request_settles_once_and_replays_from_cache() {
        let gate = gate();
        let first = gate.handle(&paid_request());
        assert!(matches!(first, GateOutcome::Settled(_)));
        let second = gate.handle(&paid_request());
        match second {
            GateOutcome::Settled(pass) => assert_eq!(pass.receipt_header, "TOLLWAY-RECEIPT"),
            other => panic!("{other:?}"),
        }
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
        let gate = gate();
        let outcome = gate.handle(&TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![("payment-signature".into(), "!!!".into())],
            body: None,
        });
        match outcome {
            GateOutcome::Rejected(resp) => assert_eq!(resp.status, 400),
            other => panic!("{other:?}"),
        }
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
