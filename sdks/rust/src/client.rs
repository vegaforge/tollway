//! Paying HTTP client for `reqwest`: turn a 402 into a policy-checked payment,
//! retry with credentials, verify `TOLLWAY-RECEIPT` and return the paid response.
//!
//! Surface:
//! - [`PaidClient`] wraps a `reqwest::Client` and pays on 402.
//! - [`PaymentMiddleware`] exposes the same flow for `reqwest-middleware`.
//!
//! Only replayable bodies ([`bytes::Bytes`]) are paid for. A streaming body
//! fails before paying with [`Error::Unsupported`].

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;

use crate::keyset::KeySet;
use crate::policy::{Policy, PolicyDecision, PolicyHistoryEntry, PolicyIntent};
use crate::receipt::{parse_signed_receipt_value, verify_signed_receipt};
use crate::x402::{
    decode_payment_required, encode_payment_signature, ApprovedOffer, AuthSigner,
    PaymentRequirements,
};
use crate::{Error, Result};

/// Classified settlement failure, mirroring `packages/client/src/retry.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettlementOutcome {
    /// Safe to sign a fresh authorization and retry once.
    RetryableWithFreshAuth { reason: String },
    /// Resend the identical payment header; never sign again.
    SettlementInProgress { retry_after_ms: u64 },
    /// Never retried automatically; the caller reconciles.
    Ambiguous { reason: String },
    /// Another attempt will not help.
    Fatal { reason: String },
}

/// What the client is allowed to pay, plus the policy that can refuse it.
pub struct PaymentPolicy {
    pub approved: ApprovedOffer,
    pub policy: Policy,
    pub history: Vec<PolicyHistoryEntry>,
    pub network: String,
}

/// A request the client can send twice: method, url, headers and `Bytes` body.
#[derive(Debug, Clone)]
pub struct ReplayableRequest {
    pub method: reqwest::Method,
    pub url: String,
    pub headers: reqwest::header::HeaderMap,
    pub body: Bytes,
}

/// The paid response: the service reply and the verified receipt when paid.
#[derive(Debug)]
pub struct PaidResponse {
    pub response: reqwest::Response,
    pub receipt: Option<Value>,
}

/// A paying wrapper around `reqwest::Client`. Cheap to clone, `Send + Sync`.
#[derive(Clone)]
pub struct PaidClient {
    http: reqwest::Client,
    payment: Arc<PaymentPolicy>,
    signer: Arc<dyn AuthSigner + Send + Sync>,
    keys: Arc<KeySet>,
    ledger: Arc<SpendLedger>,
}

/// What the client has spent or is about to spend, behind one lock so two
/// concurrent payments cannot both pass a budget only one fits in.
struct SpendLedger {
    history: Mutex<Vec<PolicyHistoryEntry>>,
}

impl SpendLedger {
    fn new(history: Vec<PolicyHistoryEntry>) -> Self {
        Self {
            history: Mutex::new(history),
        }
    }

    /// Checks `intent` against the policy and, if allowed, records it as spent
    /// in the same step.
    fn reserve(
        &self,
        policy: &Policy,
        intent: &PolicyIntent,
    ) -> std::result::Result<PolicyHistoryEntry, String> {
        let mut history = self.history.lock().expect("poisoned");
        let now = crate::gate::iso_now();
        let decision = policy.evaluate(&history, intent, &now);
        if !decision.allowed {
            return Err(decision.detail.unwrap_or_else(|| "not allowed".into()));
        }
        let entry = PolicyHistoryEntry {
            kind: "payment".into(),
            at: now,
            intent: intent.clone(),
        };
        history.push(entry.clone());
        Ok(entry)
    }

    /// Gives a reservation back. Only for a payment that provably did not go
    /// out: a signed payment that was sent may have settled and stays spent.
    fn release(&self, entry: &PolicyHistoryEntry) {
        let mut history = self.history.lock().expect("poisoned");
        if let Some(position) = history.iter().rposition(|held| held == entry) {
            history.remove(position);
        }
    }
}

impl PaidClient {
    pub fn new(
        http: reqwest::Client,
        payment: PaymentPolicy,
        signer: Arc<dyn AuthSigner + Send + Sync>,
        keys: KeySet,
    ) -> Self {
        let ledger = Arc::new(SpendLedger::new(payment.history.clone()));
        Self {
            http,
            payment: Arc::new(payment),
            signer,
            keys: Arc::new(keys),
            ledger,
        }
    }

    /// Sends `request` and pays if the answer is 402.
    ///
    /// Flow: parse and select the requirement, policy-check and hold the
    /// budget, settle (sign `PAYMENT-SIGNATURE`), retry, verify
    /// `TOLLWAY-RECEIPT` and its offer binding, then return the paid response.
    pub async fn send_paid(&self, request: ReplayableRequest) -> Result<PaidResponse> {
        let body = request.body.clone();
        let first = self
            .http
            .request(request.method.clone(), request.url.as_str())
            .headers(request.headers.clone())
            .body(body.clone())
            .send()
            .await
            .map_err(|e| Error::Unsupported(format!("request failed: {e}")))?;

        if first.status() != reqwest::StatusCode::PAYMENT_REQUIRED {
            return Ok(PaidResponse {
                response: first,
                receipt: None,
            });
        }

        let challenge_header = first
            .headers()
            .get(crate::x402::PAYMENT_REQUIRED_HEADER)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| Error::InvalidHeader("402 has no PAYMENT-REQUIRED".into()))?
            .to_owned();
        let required = decode_payment_required(&challenge_header)?;
        let requirement = crate::x402::select_requirement(&required, &self.payment.approved)?;

        let intent = policy_intent_from(&requirement, &request.url);
        let reservation = self
            .ledger
            .reserve(&self.payment.policy, &intent)
            .map_err(|detail| {
                Error::NoRequirement(format!("policy refused the payment: {detail}"))
            })?;

        // The preimage digest covers the replayable body so the authorization
        // cannot be moved to a different request.
        let signed = crate::x402::build_exact_payload(
            self.signer.as_ref(),
            &required,
            &requirement,
            &body,
            0,
        )
        .and_then(|payload| encode_payment_signature(&payload));
        let payment_header = match signed {
            Ok(header) => header,
            Err(err) => {
                // Nothing was signed or sent: the budget is not spent.
                self.ledger.release(&reservation);
                return Err(err);
            }
        };

        let retry = self
            .http
            .request(request.method.clone(), request.url.as_str())
            .headers(request.headers.clone())
            .header(crate::x402::PAYMENT_SIGNATURE_HEADER, payment_header)
            .body(body)
            .send()
            .await
            .map_err(|e| Error::Unsupported(format!("paid request failed: {e}")))?;

        if retry.status() == reqwest::StatusCode::PAYMENT_REQUIRED {
            // The service answered that nothing was paid.
            self.ledger.release(&reservation);
            return Err(Error::NoRequirement(
                "paid request was refused with another 402".into(),
            ));
        }
        if retry.status().is_server_error() {
            return Err(Error::Unsupported(
                "paid request may have settled; outcome is ambiguous".into(),
            ));
        }

        let receipt_header = retry
            .headers()
            .get(crate::x402::TOLLWAY_RECEIPT_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut receipt = None;
        if let Some(header) = receipt_header {
            let signed = crate::x402::decode_receipt_header(&header)?;
            let parsed = parse_signed_receipt_value(&signed)?;
            verify_signed_receipt(&parsed, &self.keys).map_err(|failure| {
                Error::Signature(format!(
                    "TOLLWAY-RECEIPT failed verification: {}",
                    failure.reason
                ))
            })?;
            assert_offer_for_request(&request.url, &parsed.receipt)?;
            assert_receipt_for_offer(&requirement, &parsed.receipt)?;
            receipt = Some(parsed.receipt);
        }
        Ok(PaidResponse {
            response: retry,
            receipt,
        })
    }

    /// Classifies a transport failure for retry (see `retry.ts`).
    pub fn classify_send_error(&self, status: Option<u16>) -> SettlementOutcome {
        match status {
            Some(402) => SettlementOutcome::RetryableWithFreshAuth {
                reason: "challenge still unpaid".into(),
            },
            Some(code) if (500..600).contains(&code) => SettlementOutcome::Ambiguous {
                reason: format!("server error {code} after send"),
            },
            Some(409) => SettlementOutcome::SettlementInProgress {
                retry_after_ms: 1_000,
            },
            Some(code) => SettlementOutcome::Fatal {
                reason: format!("status {code}"),
            },
            None => SettlementOutcome::Ambiguous {
                reason: "connection dropped".into(),
            },
        }
    }

    /// Bounded sleep used between settlement-in-progress retries.
    pub fn retry_delay(&self, outcome: &SettlementOutcome) -> Duration {
        match outcome {
            SettlementOutcome::SettlementInProgress { retry_after_ms } => {
                Duration::from_millis((*retry_after_ms).min(60_000))
            }
            _ => Duration::from_millis(0),
        }
    }
}

/// Path-and-query identity, matching `resourceIdentity` in `receipt-binding.ts`.
pub fn resource_identity(resource: &str) -> String {
    // Absolute URL: keep path and query. Otherwise the value is already a path.
    if let Some(scheme_end) = resource.find("://") {
        let rest = &resource[scheme_end + 3..];
        let path_start = rest.find('/').unwrap_or(rest.len());
        return rest[path_start..].to_string();
    }
    resource.to_string()
}

/// Fails when the receipt is for a different resource than the request.
pub fn assert_offer_for_request(requested: &str, receipt: &Value) -> Result<()> {
    let offered = receipt
        .get("resource")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if resource_identity(requested) != resource_identity(offered) {
        return Err(Error::NoRequirement(format!(
            "receipt resource {offered:?} does not match request {requested:?}"
        )));
    }
    Ok(())
}

/// Fails when a verified receipt is not for the payment that was made: the
/// payee, asset, amount and network must be the requirement's. A service that
/// signs a receipt for something else has not delivered what was paid for.
pub fn assert_receipt_for_offer(requirement: &PaymentRequirements, receipt: &Value) -> Result<()> {
    let field = |name: &str| {
        receipt
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let network = match requirement.network.as_str() {
        "stellar:testnet" => "testnet",
        "stellar:pubnet" => "mainnet",
        other => {
            return Err(Error::NoRequirement(format!(
                "cannot check a receipt for network {other:?}"
            )))
        }
    };
    let expected = [
        ("payee", requirement.pay_to.as_str()),
        ("asset", requirement.asset.as_str()),
        ("amount", requirement.amount.as_str()),
        ("network", network),
    ];
    for (name, want) in expected {
        if field(name) != want {
            return Err(Error::NoRequirement(format!(
                "receipt {name} {:?} is not the {want:?} that was paid",
                field(name)
            )));
        }
    }
    Ok(())
}

fn policy_intent_from(req: &PaymentRequirements, url: &str) -> PolicyIntent {
    PolicyIntent {
        payee: req.pay_to.clone(),
        resource: resource_identity(url),
        amount: req.amount.clone(),
        asset: req.asset.clone(),
        model: "x402".into(),
    }
}

/// Shared policy decision helper used by the actix adapter too.
pub fn decide(
    policy: &Policy,
    history: &[PolicyHistoryEntry],
    intent: &PolicyIntent,
    now: &str,
) -> PolicyDecision {
    policy.evaluate(history, intent, now)
}

/// Request extensions entry holding the verified receipt after a paid call.
#[derive(Debug, Clone)]
pub struct PaidReceipt(pub Value);

/// `reqwest-middleware` middleware that pays 402 responses.
///
/// Only empty or `Bytes` bodies can be paid for. A request whose body was
/// produced as a stream is rejected before any payment is attempted.
pub struct PaymentMiddleware {
    inner: PaidClient,
}

impl PaymentMiddleware {
    pub fn new(client: PaidClient) -> Self {
        Self { inner: client }
    }

    pub fn client(&self) -> &PaidClient {
        &self.inner
    }

    /// Pays one exchange from already-replayable parts.
    pub async fn send_paid(&self, request: ReplayableRequest) -> Result<PaidResponse> {
        self.inner.send_paid(request).await
    }
}

#[cfg(feature = "client")]
mod middleware_impl {
    use super::{PaymentMiddleware, ReplayableRequest};
    use bytes::Bytes;
    use reqwest_middleware::{Middleware, Next, Result as MiddlewareResult};

    /// reqwest-middleware does not expose request body bytes. This middleware
    /// therefore only pays empty-body requests and refuses anything else
    /// before sending, matching the "streaming bodies fail before paying" rule.
    #[async_trait::async_trait]
    impl Middleware for PaymentMiddleware {
        async fn handle(
            &self,
            req: reqwest::Request,
            extensions: &mut http::Extensions,
            next: Next<'_>,
        ) -> MiddlewareResult<reqwest::Response> {
            if req.body().is_some() {
                return Err(reqwest_middleware::Error::Middleware(anyhow_error(
                    "payment middleware only pays replayable Bytes or empty bodies",
                )));
            }
            let url = req.url().to_string();
            let method = req.method().clone();
            let headers = req.headers().clone();
            let first = next.run(req, extensions).await?;
            if first.status() != reqwest::StatusCode::PAYMENT_REQUIRED {
                return Ok(first);
            }
            let replay = ReplayableRequest {
                method,
                url,
                headers,
                body: Bytes::new(),
            };
            let paid =
                self.inner.send_paid(replay).await.map_err(|e| {
                    reqwest_middleware::Error::Middleware(anyhow_error(&e.to_string()))
                })?;
            if let Some(receipt) = paid.receipt {
                extensions.insert(super::PaidReceipt(receipt));
            }
            Ok(paid.response)
        }
    }

    fn anyhow_error(message: &str) -> anyhow::Error {
        anyhow::Error::msg(message.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(daily: &str) -> Policy {
        Policy::load_str(&format!(
            r#"{{"policyVersion":1,"budgets":{{"daily":"{daily}","timezone":"UTC"}}}}"#
        ))
        .unwrap()
    }

    fn intent(amount: &str) -> PolicyIntent {
        PolicyIntent {
            payee: "G".into(),
            resource: "/r".into(),
            amount: amount.into(),
            asset: "C".into(),
            model: "x402".into(),
        }
    }

    #[test]
    fn spending_is_remembered_so_the_budget_runs_out() {
        let ledger = SpendLedger::new(vec![]);
        let policy = policy("100");
        ledger.reserve(&policy, &intent("60")).unwrap();
        assert!(ledger.reserve(&policy, &intent("60")).is_err());
        ledger.reserve(&policy, &intent("40")).unwrap();
    }

    #[test]
    fn a_released_reservation_frees_the_budget() {
        let ledger = SpendLedger::new(vec![]);
        let policy = policy("100");
        let held = ledger.reserve(&policy, &intent("100")).unwrap();
        assert!(ledger.reserve(&policy, &intent("1")).is_err());
        ledger.release(&held);
        ledger.reserve(&policy, &intent("100")).unwrap();
    }

    #[test]
    fn concurrent_payments_cannot_jointly_exceed_the_budget() {
        let ledger = Arc::new(SpendLedger::new(vec![]));
        let policy = Arc::new(policy("10"));
        let handles: Vec<_> = (0..50)
            .map(|_| {
                let (ledger, policy) = (Arc::clone(&ledger), Arc::clone(&policy));
                std::thread::spawn(move || ledger.reserve(&policy, &intent("1")).is_ok())
            })
            .collect();
        let admitted = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count();
        assert_eq!(admitted, 10);
    }

    #[test]
    fn history_given_at_the_start_counts() {
        let earlier = PolicyHistoryEntry {
            kind: "payment".into(),
            at: crate::gate::iso_now(),
            intent: intent("90"),
        };
        let ledger = SpendLedger::new(vec![earlier]);
        assert!(ledger.reserve(&policy("100"), &intent("20")).is_err());
    }

    fn requirement() -> PaymentRequirements {
        PaymentRequirements {
            scheme: "exact".into(),
            network: "stellar:testnet".into(),
            asset: "C".into(),
            amount: "100".into(),
            pay_to: "G".into(),
            max_timeout_seconds: 60,
            extra: None,
        }
    }

    #[test]
    fn a_receipt_for_another_payee_amount_asset_or_network_is_refused() {
        let good = serde_json::json!({
            "payee": "G", "asset": "C", "amount": "100", "network": "testnet"
        });
        assert!(assert_receipt_for_offer(&requirement(), &good).is_ok());
        for (field, value) in [
            ("payee", "GOTHER"),
            ("asset", "COTHER"),
            ("amount", "1"),
            ("network", "mainnet"),
        ] {
            let mut bad = good.clone();
            bad[field] = serde_json::json!(value);
            assert!(
                assert_receipt_for_offer(&requirement(), &bad).is_err(),
                "{field} must be checked"
            );
        }
    }

    #[test]
    fn the_receipt_must_be_for_the_requested_resource() {
        let receipt = serde_json::json!({ "resource": "/paid" });
        assert!(assert_offer_for_request("https://svc.test/paid", &receipt).is_ok());
        assert!(assert_offer_for_request("https://svc.test/other", &receipt).is_err());
    }
}
