//! Route table in front of the paywall gate, for tower and axum (#450).
//!
//! [`Gate`] matches a request against a validated [`RouteTable`], builds the
//! paywall for the matched offer and lets it decide. Verification, settling,
//! replay protection and receipt signing all happen in
//! [`crate::gate::PaywallGate`]; this module only chooses which offer applies
//! and reports the result in a shape handlers can use.
//!
//! The paywall calls the facilitator synchronously. In an async server, run
//! [`Gate::check`] where blocking is acceptable (a blocking task or a thread
//! pool), not on a reactor thread.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::Value;

use crate::cache::SettlementCache;
use crate::facilitator::FacilitatorClient;
use crate::gate::{
    GateOutcome as PaywallOutcome, GateResponse, PassThrough, PaymentOption, PaywallConfig,
    PaywallGate, TollwayRequest,
};
use crate::route_table::{RouteConfig, RouteTable, RouteTableMatch};
use crate::telemetry::{self, MemoryExporter, PaymentOutcome};
use crate::{Error, Result};

/// The most paywalls kept per gate. A route with a `:param` makes one paywall
/// per distinct path, and a client chooses the path, so the map is bounded.
/// Beyond the cap a paywall is built for the request and dropped; the shared
/// settlement cache still stops a payment being settled twice.
const MAX_PAYWALLS: usize = 1024;

/// The header that carries the signed receipt on a paid response.
pub const RECEIPT_HEADER: &str = "TOLLWAY-RECEIPT";

/// Something that decides one request against one offer.
///
/// Implemented by [`PaywallGate`]; a test double can implement it too.
pub trait Paywall: Send + Sync {
    fn handle(&self, request: &TollwayRequest) -> PaywallOutcome;
}

impl<C: SettlementCache, F: FacilitatorClient> Paywall for PaywallGate<C, F> {
    fn handle(&self, request: &TollwayRequest) -> PaywallOutcome {
        PaywallGate::handle(self, request)
    }
}

/// Builds the paywall for one matched offer. The closure owns the shared
/// cache, facilitator and signer, so every route settles through the same
/// ones.
pub type PaywallFactory =
    dyn Fn(PaywallConfig) -> std::result::Result<Arc<dyn Paywall>, String> + Send + Sync;

/// A payment the gate verified and settled, handed to the handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub payer: String,
    pub payee: String,
    pub amount: String,
    pub asset: String,
    pub network: String,
    pub resource: String,
    /// The receipt id (the payment's nonce).
    pub payment_id: String,
    /// The signed receipt exactly as the gate issued it.
    pub signed: Value,
    /// The value of the `TOLLWAY-RECEIPT` response header.
    pub header_value: String,
}

impl Receipt {
    fn from_pass_through(pass: &PassThrough) -> Result<Self> {
        let body = pass
            .receipt
            .get("receipt")
            .ok_or_else(|| Error::CorruptReceipt("the signed receipt has no body".into()))?;
        let text = |field: &str| -> Result<String> {
            body.get(field)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| Error::CorruptReceipt(format!("the receipt has no {field}")))
        };
        Ok(Self {
            payer: text("payer")?,
            payee: text("payee")?,
            amount: text("amount")?,
            asset: text("asset")?,
            network: text("network")?,
            resource: text("resource")?,
            payment_id: text("id")?,
            signed: pass.receipt.clone(),
            header_value: pass.receipt_header.clone(),
        })
    }
}

/// What the gate decided for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// The route is free; pass the request through.
    Free,
    /// Payment verified and settled; the handler may run.
    Paid(Receipt),
    /// Answer the client with this response: a 402 challenge, or a rejection.
    Respond(ResponseParts),
}

/// A response the adapter sends as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseParts {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl From<GateResponse> for ResponseParts {
    fn from(response: GateResponse) -> Self {
        Self {
            status: response.status,
            headers: response.headers,
            body: response.body,
        }
    }
}

fn plain(status: u16, message: &str) -> GateOutcome {
    GateOutcome::Respond(ResponseParts {
        status,
        headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())],
        body: message.as_bytes().to_vec(),
    })
}

/// A route table in front of real paywalls.
#[derive(Clone)]
pub struct Gate {
    inner: Arc<GateInner>,
    exporter: Option<MemoryExporter>,
}

struct GateInner {
    table: RouteTable,
    factory: Box<PaywallFactory>,
    paywalls: Mutex<HashMap<String, Arc<dyn Paywall>>>,
}

impl Gate {
    /// A gate over `table`. `factory` builds the paywall for each matched
    /// offer from the shared cache, facilitator and signer it owns.
    pub fn new(
        table: RouteTable,
        factory: impl Fn(PaywallConfig) -> std::result::Result<Arc<dyn Paywall>, String>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(GateInner {
                table,
                factory: Box::new(factory),
                paywalls: Mutex::new(HashMap::new()),
            }),
            exporter: None,
        }
    }

    /// Records a counter and a latency histogram per request (see
    /// [`telemetry::record_payment`]).
    pub fn with_exporter(mut self, exporter: MemoryExporter) -> Self {
        self.exporter = Some(exporter);
        self
    }

    /// Decides one request. Blocks while the facilitator answers.
    pub fn check(&self, request: &TollwayRequest) -> GateOutcome {
        let started = Instant::now();
        let matched = match self.inner.table.match_route(&request.method, &request.url) {
            Ok(Some(matched)) => matched,
            Ok(None) => return GateOutcome::Free,
            Err(err) => return plain(400, &err.to_string()),
        };
        let outcome = self.decide(&matched, request);
        if let Some(exporter) = &self.exporter {
            let recorded = match &outcome {
                GateOutcome::Paid(_) => PaymentOutcome::Settled,
                GateOutcome::Respond(response) if response.status == 402 => PaymentOutcome::Skipped,
                _ => PaymentOutcome::Failed,
            };
            telemetry::record_payment(
                exporter,
                recorded,
                "x402",
                &matched.asset,
                started.elapsed().as_secs_f64(),
            );
        }
        outcome
    }

    fn decide(&self, matched: &RouteTableMatch, request: &TollwayRequest) -> GateOutcome {
        let paywall = match self.paywall_for(matched) {
            Ok(paywall) => paywall,
            Err(err) => return plain(500, &format!("the paywall could not be built: {err}")),
        };
        match paywall.handle(request) {
            PaywallOutcome::Allowed => GateOutcome::Free,
            PaywallOutcome::Settled(pass) => match Receipt::from_pass_through(&pass) {
                Ok(receipt) => GateOutcome::Paid(receipt),
                Err(err) => plain(500, &err.to_string()),
            },
            PaywallOutcome::Rejected(response) => GateOutcome::Respond((*response).into()),
        }
    }

    fn paywall_for(
        &self,
        matched: &RouteTableMatch,
    ) -> std::result::Result<Arc<dyn Paywall>, String> {
        let resource = matched
            .configured_resource
            .clone()
            .unwrap_or_else(|| matched.resource.clone());
        let key = format!("{}\n{}", matched.key, resource);
        if let Some(found) = self.inner.paywalls.lock().expect("poisoned").get(&key) {
            return Ok(Arc::clone(found));
        }
        let config = PaywallConfig {
            resource,
            options: matched
                .accepts
                .iter()
                .map(|option| PaymentOption {
                    amount: option.amount.clone(),
                    asset: option.asset.clone(),
                    pay_to: option.pay_to.clone(),
                    network: option.network.clone(),
                    max_timeout_seconds: None,
                })
                .collect(),
            receipt_v2: false,
        };
        let built = (self.inner.factory)(config)?;
        let mut paywalls = self.inner.paywalls.lock().expect("poisoned");
        if let Some(raced) = paywalls.get(&key) {
            return Ok(Arc::clone(raced));
        }
        if paywalls.len() < MAX_PAYWALLS {
            paywalls.insert(key, Arc::clone(&built));
        }
        Ok(built)
    }
}

/// Status, headers and body for a [`GateOutcome`].
pub fn outcome_response(outcome: &GateOutcome) -> (u16, Vec<(String, String)>, Vec<u8>) {
    match outcome {
        GateOutcome::Free => (200, Vec::new(), Vec::new()),
        GateOutcome::Paid(receipt) => (
            200,
            vec![(RECEIPT_HEADER.to_string(), receipt.header_value.clone())],
            Vec::new(),
        ),
        GateOutcome::Respond(response) => (
            response.status,
            response.headers.clone(),
            response.body.clone(),
        ),
    }
}

/// Shared body buffer used by the tower layer for body binding once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BufferedBody {
    pub bytes: Vec<u8>,
}

impl BufferedBody {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }
}

/// A per-route price for the axum convenience layer.
#[derive(Debug, Clone)]
pub struct PaidRoute {
    pub method: String,
    pub path: String,
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
}

impl PaidRoute {
    pub fn config(&self) -> RouteConfig {
        RouteConfig {
            amount: self.amount.clone(),
            asset: self.asset.clone(),
            pay_to: self.pay_to.clone(),
            network: self.network.clone(),
            resource: None,
            accepts: None,
        }
    }
}

/// Builds a one-entry route table for a single paid route.
pub fn single_route_table(route: &PaidRoute) -> Result<RouteTable> {
    let key = format!("{} {}", route.method.to_ascii_uppercase(), route.path);
    let map = BTreeMap::from([(key, route.config())]);
    RouteTable::new(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::InMemorySettlementCache;
    use crate::facilitator::MockFacilitator;
    use crate::gate::{PaywallDeps, ReceiptSigner};
    use serde_json::json;

    struct StubSigner;

    impl ReceiptSigner for StubSigner {
        fn sign(&self, body: &Value) -> std::result::Result<Value, String> {
            Ok(json!({
                "receipt": body,
                "signature": { "keyId": "test-key", "algorithm": "Ed25519", "value": "c2ln" }
            }))
        }
    }

    fn config() -> RouteConfig {
        RouteConfig {
            amount: "100".into(),
            asset: "C".into(),
            pay_to: "G".into(),
            network: "stellar:testnet".into(),
            resource: None,
            accepts: None,
        }
    }

    fn gate() -> Gate {
        let table = RouteTable::new(BTreeMap::from([
            ("GET /paid".to_string(), config()),
            ("GET /items/:id".to_string(), config()),
        ]))
        .unwrap();
        let cache = Arc::new(InMemorySettlementCache::with_defaults());
        let facilitator = Arc::new(MockFacilitator);
        Gate::new(table, move |config| {
            let gate = PaywallGate::new(
                config,
                PaywallDeps {
                    cache: Arc::clone(&cache),
                    facilitator: Arc::clone(&facilitator),
                    signer: Box::new(StubSigner),
                },
            )?;
            Ok(Arc::new(gate) as Arc<dyn Paywall>)
        })
    }

    fn request(method: &str, url: &str, payload: Option<Value>) -> TollwayRequest {
        let headers = payload
            .map(|payload| {
                use base64::{engine::general_purpose::STANDARD, Engine};
                let payment = json!({ "x402Version": 2, "payload": payload, "accepted": {} });
                vec![(
                    "payment-signature".to_string(),
                    STANDARD.encode(payment.to_string()),
                )]
            })
            .unwrap_or_default();
        TollwayRequest {
            method: method.into(),
            url: url.into(),
            headers,
            body: None,
        }
    }

    fn paid(url: &str, tx: &str) -> TollwayRequest {
        request("GET", url, Some(json!({ "transaction": tx })))
    }

    #[test]
    fn an_unmatched_route_is_free() {
        assert_eq!(
            gate().check(&request("GET", "/open", None)),
            GateOutcome::Free
        );
        assert_eq!(
            gate().check(&request("POST", "/paid", None)),
            GateOutcome::Free
        );
    }

    #[test]
    fn an_unpaid_request_gets_the_real_402() {
        match gate().check(&request("GET", "/paid", None)) {
            GateOutcome::Respond(response) => {
                assert_eq!(response.status, 402);
                assert!(!response.headers.is_empty());
            }
            other => panic!("expected a 402, got {other:?}"),
        }
    }

    #[test]
    fn a_header_that_only_names_the_amount_and_asset_is_not_a_payment() {
        // The stub this replaced granted access to any header containing the
        // amount and asset text.
        let forged = TollwayRequest {
            method: "GET".into(),
            url: "/paid".into(),
            headers: vec![(
                "payment-signature".into(),
                "receipt resource=/paid amount=100 asset=C".into(),
            )],
            body: None,
        };
        match gate().check(&forged) {
            GateOutcome::Respond(response) => assert_ne!(response.status, 200),
            other => panic!("a forged header must not pay: {other:?}"),
        }
        let receipt_only = TollwayRequest {
            headers: vec![("tollway-receipt".into(), "amount=100 asset=C /paid".into())],
            ..forged
        };
        assert!(!matches!(gate().check(&receipt_only), GateOutcome::Paid(_)));
    }

    #[test]
    fn a_real_payment_is_settled_and_returns_a_signed_receipt() {
        match gate().check(&paid("/paid", "tx-1")) {
            GateOutcome::Paid(receipt) => {
                assert_eq!(receipt.resource, "/paid");
                assert_eq!(receipt.amount, "100");
                assert_eq!(receipt.payee, "G");
                assert_eq!(receipt.signed["signature"]["keyId"], "test-key");
                let (status, headers, _) = outcome_response(&GateOutcome::Paid(receipt.clone()));
                assert_eq!(status, 200);
                assert!(headers
                    .iter()
                    .any(|(name, value)| name == RECEIPT_HEADER && *value == receipt.header_value));
            }
            other => panic!("expected a paid outcome, got {other:?}"),
        }
    }

    #[test]
    fn a_payment_for_one_path_does_not_unlock_another() {
        let gate = gate();
        let first = gate.check(&paid("/items/1", "tx-shared"));
        assert!(matches!(first, GateOutcome::Paid(_)));
        match gate.check(&paid("/items/2", "tx-shared")) {
            GateOutcome::Respond(response) => assert_eq!(response.status, 409),
            other => panic!("the same payment must not unlock /items/2: {other:?}"),
        }
    }

    #[test]
    fn replaying_a_payment_does_not_settle_twice() {
        let gate = gate();
        let a = gate.check(&paid("/paid", "tx-replay"));
        let b = gate.check(&paid("/paid", "tx-replay"));
        let (GateOutcome::Paid(a), GateOutcome::Paid(b)) = (a, b) else {
            panic!("both calls should be answered with the one settled receipt");
        };
        assert_eq!(a.payment_id, b.payment_id);
        assert_eq!(a.signed, b.signed);
    }

    #[test]
    fn a_bad_path_is_a_400() {
        match gate().check(&request("GET", "relative", None)) {
            GateOutcome::Respond(response) => assert_eq!(response.status, 400),
            other => panic!("expected a 400, got {other:?}"),
        }
    }

    #[test]
    fn the_paywalls_kept_are_bounded() {
        let gate = gate();
        for i in 0..(MAX_PAYWALLS + 50) {
            let _ = gate.check(&request("GET", &format!("/items/{i}"), None));
        }
        assert!(gate.inner.paywalls.lock().unwrap().len() <= MAX_PAYWALLS);
    }

    #[test]
    fn a_factory_error_is_a_500_not_a_free_pass() {
        let table = RouteTable::new(BTreeMap::from([("GET /paid".to_string(), config())])).unwrap();
        let gate = Gate::new(table, |_| Err("no signer".to_string()));
        match gate.check(&request("GET", "/paid", None)) {
            GateOutcome::Respond(response) => assert_eq!(response.status, 500),
            other => panic!("expected a 500, got {other:?}"),
        }
    }

    #[test]
    fn telemetry_counts_settled_and_skipped_requests() {
        let exporter = MemoryExporter::new();
        let gate = gate().with_exporter(exporter.clone());
        let _ = gate.check(&request("GET", "/paid", None));
        let _ = gate.check(&paid("/paid", "tx-metric"));
        assert!(!exporter.metrics().is_empty());
    }

    #[test]
    fn outcome_response_keeps_a_rejections_status_and_body() {
        let (status, _, body) = outcome_response(&GateOutcome::Respond(ResponseParts {
            status: 409,
            headers: vec![],
            body: b"replay".to_vec(),
        }));
        assert_eq!((status, body), (409, b"replay".to_vec()));
    }
}
