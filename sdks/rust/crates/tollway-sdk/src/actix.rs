//! actix-web middleware that puts the payment gate in front of a service.
//!
//! The body is read once into `web::Bytes`, checked against the gate (or route
//! table), and re-inserted as the payload so the downstream handler still sees
//! it. A verified receipt is available as a request extension
//! ([`VerifiedReceipt`]).

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::future::{ready, Ready};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use actix_web::{
    body::EitherBody,
    dev::{Service, ServiceRequest, ServiceResponse, Transform},
    web, Error, HttpMessage, HttpResponse,
};
use base64::Engine;
use serde_json::Value;

use crate::keyset::KeySet;
use crate::policy::{Policy, PolicyHistoryEntry, PolicyIntent};
use crate::receipt::{parse_signed_receipt_value, verify_signed_receipt};
use crate::x402::{
    decode_payment_required, select_requirement, ApprovedOffer, PaymentRequired,
    PaymentRequirements, EXACT_SCHEME, PAYMENT_REQUIRED_HEADER, PAYMENT_SIGNATURE_HEADER,
    TOLLWAY_RECEIPT_HEADER,
};

/// Verified receipt stored on the request after the gate admits it.
#[derive(Debug, Clone)]
pub struct VerifiedReceipt(pub Value);

/// One paid route: the offer the gate accepts and the path it binds.
#[derive(Debug, Clone)]
pub struct GateRoute {
    pub path: String,
    pub approved: ApprovedOffer,
}

/// Gate configuration: a single offer or a route table, plus keys and policy.
#[derive(Clone)]
pub struct GateConfig {
    pub routes: Vec<GateRoute>,
    pub keys: KeySet,
    pub policy: Policy,
    pub history: Vec<PolicyHistoryEntry>,
    /// Incoming header name carrying a signed receipt (default `TOLLWAY-RECEIPT`).
    pub receipt_header: String,
    /// Header name the gate uses to answer 402 (default `PAYMENT-REQUIRED`).
    pub payment_required_header: String,
    /// Receipts already admitted. Shared by every clone of the config, so all
    /// workers of one server agree.
    pub seen: Arc<Mutex<SeenReceipts>>,
}

/// The most receipt ids remembered. The oldest are forgotten first, so a
/// receipt older than this many admissions could be used again; the receipt
/// is a one-time proof of a payment, not a lasting credential.
pub const MAX_SEEN_RECEIPTS: usize = 100_000;

/// Receipt ids the gate has admitted.
#[derive(Debug, Default)]
pub struct SeenReceipts {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

impl SeenReceipts {
    /// Records `id`. `false` when it was already admitted.
    fn admit(&mut self, id: &str) -> bool {
        if !self.ids.insert(id.to_string()) {
            return false;
        }
        self.order.push_back(id.to_string());
        while self.order.len() > MAX_SEEN_RECEIPTS {
            if let Some(oldest) = self.order.pop_front() {
                self.ids.remove(&oldest);
            }
        }
        true
    }
}

impl GateConfig {
    /// A single-offer gate.
    pub fn single(
        path: impl Into<String>,
        approved: ApprovedOffer,
        keys: KeySet,
        policy: Policy,
    ) -> Self {
        Self {
            routes: vec![GateRoute {
                path: path.into(),
                approved,
            }],
            keys,
            policy,
            history: Vec::new(),
            receipt_header: TOLLWAY_RECEIPT_HEADER.into(),
            payment_required_header: PAYMENT_REQUIRED_HEADER.into(),
            seen: Arc::new(Mutex::new(SeenReceipts::default())),
        }
    }

    /// The route whose path is exactly `path`. A path no route names is not
    /// paid for and passes through.
    fn route_for(&self, path: &str) -> Option<&GateRoute> {
        self.routes.iter().find(|r| r.path == path)
    }
}

/// actix transform that installs the payment gate.
pub struct TollwayGate {
    config: Rc<GateConfig>,
}

impl TollwayGate {
    pub fn new(config: GateConfig) -> Self {
        Self {
            config: Rc::new(config),
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for TollwayGate
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type InitError = ();
    type Transform = TollwayGateMiddleware<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(TollwayGateMiddleware {
            service: Rc::new(RefCell::new(service)),
            config: self.config.clone(),
        }))
    }
}

/// The installed middleware service.
pub struct TollwayGateMiddleware<S> {
    service: Rc<RefCell<S>>,
    config: Rc<GateConfig>,
}

type LocalBoxFuture<T> = Pin<Box<dyn std::future::Future<Output = T>>>;

impl<S, B> Service<ServiceRequest> for TollwayGateMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Future = LocalBoxFuture<Result<Self::Response, Self::Error>>;

    fn poll_ready(&self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.service.borrow_mut().poll_ready(cx)
    }

    fn call(&self, mut req: ServiceRequest) -> Self::Future {
        let service = self.service.clone();
        let config = self.config.clone();
        Box::pin(async move {
            // Read the body once into Bytes, then put it back for the handler.
            let body = match read_body(&mut req).await {
                Ok(bytes) => bytes,
                Err(message) => {
                    return Ok(req.into_response(
                        HttpResponse::BadRequest()
                            .body(message)
                            .map_into_right_body(),
                    ));
                }
            };
            req.set_payload(body.clone().into());

            let path = req.path().to_string();
            let target = req
                .uri()
                .path_and_query()
                .map(|p| p.as_str().to_string())
                .unwrap_or_else(|| path.clone());
            let Some(route) = config.route_for(&path) else {
                // Not a paid route: nothing to charge for.
                // Take the borrow only to start the call: holding it across the await
                // would panic a second request that arrives meanwhile.
                let pending = service.borrow_mut().call(req);
                let res = pending.await?;
                return Ok(res.map_into_left_body());
            };

            // Admit a request that already carries a verified receipt.
            if let Some(raw) = req
                .headers()
                .get(config.receipt_header.as_str())
                .and_then(|v| v.to_str().ok())
            {
                match admit_receipt(raw, &config, &route.approved, &target) {
                    Ok(receipt) => {
                        req.extensions_mut().insert(VerifiedReceipt(receipt));
                        // Take the borrow only to start the call: holding it across the await
                        // would panic a second request that arrives meanwhile.
                        let pending = service.borrow_mut().call(req);
                        let res = pending.await?;
                        return Ok(res.map_into_left_body());
                    }
                    Err(reason) => {
                        return Ok(req.into_response(
                            HttpResponse::Unauthorized()
                                .body(format!("receipt rejected: {reason}"))
                                .map_into_right_body(),
                        ));
                    }
                }
            }

            // Unpaid: answer 402 with a PAYMENT-REQUIRED challenge for this path.
            let offered = PaymentRequired {
                x402_version: 2,
                error: Some("payment required".into()),
                resource: serde_json::json!({ "url": path }),
                accepts: vec![PaymentRequirements {
                    scheme: EXACT_SCHEME.into(),
                    network: route.approved.network.clone(),
                    asset: route.approved.asset.clone(),
                    amount: route.approved.max_amount.to_string(),
                    pay_to: route.approved.pay_to.clone(),
                    max_timeout_seconds: 60,
                    extra: None,
                }],
            };
            let encoded = base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec(&offered).unwrap_or_default());
            let mut builder = HttpResponse::PaymentRequired();
            builder.insert_header((config.payment_required_header.as_str(), encoded));
            // Unpaid path: also accept PAYMENT-SIGNATURE in a later version.
            let _ = PAYMENT_SIGNATURE_HEADER;
            Ok(req.into_response(builder.finish().map_into_right_body()))
        })
    }
}

async fn read_body(req: &mut ServiceRequest) -> Result<web::Bytes, String> {
    use futures_util::StreamExt;
    let mut payload = req.take_payload();
    let mut collected: Vec<u8> = Vec::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|e| format!("failed to read body: {e}"))?;
        collected.extend_from_slice(&chunk);
    }
    Ok(web::Bytes::from(collected))
}

fn admit_receipt(
    raw: &str,
    config: &GateConfig,
    approved: &ApprovedOffer,
    target: &str,
) -> Result<Value, String> {
    let text = raw.trim();
    let json = if text.starts_with('{') {
        text.to_string()
    } else {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim_end_matches('='))
            .map_err(|e| format!("receipt header is not base64: {e}"))?;
        String::from_utf8(bytes).map_err(|e| format!("receipt header is not UTF-8: {e}"))?
    };
    let value: Value =
        serde_json::from_str(&json).map_err(|e| format!("receipt is not JSON: {e}"))?;
    let signed = parse_signed_receipt_value(&value).map_err(|e| e.to_string())?;
    verify_signed_receipt(&signed, &config.keys).map_err(|f| f.reason)?;
    check_receipt_binding(&signed.receipt, approved, target)?;

    let field = |name: &str| -> String {
        signed
            .receipt
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let intent = PolicyIntent {
        payee: field("payee"),
        resource: field("resource"),
        amount: field("amount"),
        asset: field("asset"),
        model: field("model"),
    };
    // The gate binds the receipt to this request's path-and-query.
    let decision = config
        .policy
        .evaluate(&config.history, &intent, "1970-01-01T00:00:00Z");
    if !decision.allowed {
        return Err(decision
            .detail
            .unwrap_or_else(|| "policy refused the receipt".into()));
    }
    let id = signed
        .receipt
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !config.seen.lock().expect("poisoned").admit(id) {
        return Err("receipt was already used".into());
    }
    Ok(signed.receipt)
}

/// The path and query of a receipt's `resource`, which may be a URL.
fn target_of(resource: &str) -> &str {
    match resource.find("://") {
        Some(scheme_end) => {
            let rest = &resource[scheme_end + 3..];
            &rest[rest.find('/').unwrap_or(rest.len())..]
        }
        None => resource,
    }
}

/// A signature proves a service signed the receipt, not that it is for this
/// request. The receipt must name this resource, this payee, asset and
/// network, and the price this route asks.
fn check_receipt_binding(
    receipt: &Value,
    approved: &ApprovedOffer,
    target: &str,
) -> Result<(), String> {
    let field = |name: &str| {
        receipt
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    if target_of(field("resource")) != target {
        return Err(format!(
            "receipt is for {:?}, not {target:?}",
            field("resource")
        ));
    }
    let network = match approved.network.as_str() {
        "stellar:testnet" => "testnet",
        "stellar:pubnet" => "mainnet",
        other => return Err(format!("cannot check a receipt for network {other:?}")),
    };
    for (name, want) in [
        ("payee", approved.pay_to.as_str()),
        ("asset", approved.asset.as_str()),
        ("network", network),
    ] {
        if field(name) != want {
            return Err(format!("receipt {name} {:?} is not {want:?}", field(name)));
        }
    }
    let paid = crate::parse_amount(field("amount")).map_err(|e| e.to_string())?;
    if paid != approved.max_amount {
        return Err(format!(
            "receipt amount {paid} is not the price {}",
            approved.max_amount
        ));
    }
    Ok(())
}

/// Decodes a `PAYMENT-REQUIRED` challenge for tests and the CLI.
pub fn decode_challenge(header: &str) -> crate::Result<PaymentRequired> {
    decode_payment_required(header)
}

/// Picks a requirement for a gate route (tests and the client).
pub fn pick_requirement(
    required: &PaymentRequired,
    approved: &ApprovedOffer,
) -> crate::Result<PaymentRequirements> {
    select_requirement(required, approved)
}

/// Header name for the payment signature on the retry.
pub fn payment_signature_header() -> &'static str {
    PAYMENT_SIGNATURE_HEADER
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::{sign_receipt_body, VerifyingKeyPair};
    use actix_web::{http::StatusCode, test, web, App, HttpResponse};
    use serde_json::json;

    const PAYEE: &str = "GPAYEE";
    const ASSET: &str = "CASSET";

    fn offer() -> ApprovedOffer {
        ApprovedOffer {
            asset: ASSET.into(),
            pay_to: PAYEE.into(),
            network: "stellar:testnet".into(),
            max_amount: 100,
        }
    }

    fn signer() -> VerifyingKeyPair {
        VerifyingKeyPair::new("key-1", [7u8; 32])
    }

    fn config() -> GateConfig {
        let mut keys = KeySet::new();
        keys.insert("key-1", signer().verifying_key());
        GateConfig::single(
            "/premium",
            offer(),
            keys,
            Policy::load_str(r#"{"policyVersion":1}"#).unwrap(),
        )
    }

    fn body(id: &str) -> Value {
        json!({
            "version": 1,
            "id": id,
            "issuedAt": "2026-12-18T00:00:00.000Z",
            "payee": PAYEE,
            "asset": ASSET,
            "model": "x402",
            "resource": "/premium",
            "settlement": {"kind": "transaction", "txHash": "tx-001"},
            "network": "testnet",
            "payer": "GPAYER",
            "amount": "100",
        })
    }

    fn header_for(body: &Value) -> String {
        let signed = sign_receipt_body(&signer(), body).unwrap();
        serde_json::to_string(&signed).unwrap()
    }

    async fn status(config: GateConfig, path: &str, receipt: Option<String>) -> StatusCode {
        let app = test::init_service(
            App::new()
                .wrap(TollwayGate::new(config))
                .route(
                    "/premium",
                    web::get().to(|| async { HttpResponse::Ok().body("paid") }),
                )
                .route(
                    "/open",
                    web::get().to(|| async { HttpResponse::Ok().body("free") }),
                ),
        )
        .await;
        let mut request = test::TestRequest::get().uri(path);
        if let Some(receipt) = receipt {
            request = request.insert_header((TOLLWAY_RECEIPT_HEADER, receipt));
        }
        test::call_service(&app, request.to_request())
            .await
            .status()
    }

    #[actix_web::test]
    async fn an_unpaid_request_gets_a_402() {
        assert_eq!(
            status(config(), "/premium", None).await,
            StatusCode::PAYMENT_REQUIRED
        );
    }

    #[actix_web::test]
    async fn a_route_nobody_charges_for_passes_through() {
        assert_eq!(status(config(), "/open", None).await, StatusCode::OK);
    }

    #[actix_web::test]
    async fn a_receipt_for_this_route_is_admitted() {
        let receipt = header_for(&body("r1"));
        assert_eq!(
            status(config(), "/premium", Some(receipt)).await,
            StatusCode::OK
        );
    }

    #[actix_web::test]
    async fn a_receipt_admits_only_one_request() {
        let config = config();
        let receipt = header_for(&body("r-once"));
        assert_eq!(
            status(config.clone(), "/premium", Some(receipt.clone())).await,
            StatusCode::OK
        );
        assert_eq!(
            status(config, "/premium", Some(receipt)).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[actix_web::test]
    async fn a_receipt_for_another_resource_payee_asset_network_or_price_is_refused() {
        for (field, value) in [
            ("resource", "/other"),
            ("payee", "GOTHER"),
            ("asset", "COTHER"),
            ("network", "mainnet"),
            ("amount", "1"),
        ] {
            let mut forged = body(&format!("r-{field}"));
            forged[field] = json!(value);
            assert_eq!(
                status(config(), "/premium", Some(header_for(&forged))).await,
                StatusCode::UNAUTHORIZED,
                "{field} must be checked"
            );
        }
    }

    #[actix_web::test]
    async fn a_receipt_signed_by_an_unknown_key_is_refused() {
        let stranger = VerifyingKeyPair::new("key-1", [9u8; 32]);
        let signed = sign_receipt_body(&stranger, &body("r-stranger")).unwrap();
        let receipt = serde_json::to_string(&signed).unwrap();
        assert_eq!(
            status(config(), "/premium", Some(receipt)).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[actix_web::test]
    async fn the_memory_of_used_receipts_is_bounded() {
        let mut seen = SeenReceipts::default();
        for i in 0..(MAX_SEEN_RECEIPTS + 10) {
            assert!(seen.admit(&format!("id-{i}")));
        }
        assert!(seen.ids.len() <= MAX_SEEN_RECEIPTS);
        assert!(!seen.admit(&format!("id-{}", MAX_SEEN_RECEIPTS + 9)));
    }
}
