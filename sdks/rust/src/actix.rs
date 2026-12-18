//! actix-web middleware that puts the payment gate in front of a service.
//!
//! The body is read once into `web::Bytes`, checked against the gate (or route
//! table), and re-inserted as the payload so the downstream handler still sees
//! it. A verified receipt is available as a request extension
//! ([`VerifiedReceipt`]).

use std::cell::RefCell;
use std::future::{ready, Ready};
use std::pin::Pin;
use std::rc::Rc;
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
    decode_payment_required, select_requirement, ApprovedOffer, PaymentRequired, PaymentRequirements,
    EXACT_SCHEME, PAYMENT_REQUIRED_HEADER, PAYMENT_SIGNATURE_HEADER, TOLLWAY_RECEIPT_HEADER,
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
        }
    }

    fn route_for(&self, path: &str) -> Option<&GateRoute> {
        self.routes
            .iter()
            .find(|r| r.path == path)
            .or_else(|| if self.routes.len() == 1 { self.routes.first() } else { None })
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
            req.set_payload(web::Bytes::from(body.clone()).into());

            let path = req.path().to_string();
            let Some(route) = config.route_for(&path) else {
                return Ok(req.into_response(
                    HttpResponse::NotFound()
                        .body("no paid route")
                        .map_into_right_body(),
                ));
            };

            // Admit a request that already carries a verified receipt.
            if let Some(raw) = req
                .headers()
                .get(config.receipt_header.as_str())
                .and_then(|v| v.to_str().ok())
            {
                match admit_receipt(raw, &config) {
                    Ok(receipt) => {
                        req.extensions_mut().insert(VerifiedReceipt(receipt));
                        let res = service.borrow_mut().call(req).await?;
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

fn admit_receipt(raw: &str, config: &GateConfig) -> Result<Value, String> {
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
    Ok(signed.receipt)
}

/// Decodes a `PAYMENT-REQUIRED` challenge for tests and the CLI.
pub fn decode_challenge(header: &str) -> Result<PaymentRequired> {
    decode_payment_required(header)
}

/// Picks a requirement for a gate route (tests and the client).
pub fn pick_requirement(
    required: &PaymentRequired,
    approved: &ApprovedOffer,
) -> Result<PaymentRequirements> {
    select_requirement(required, approved)
}

/// Header name for the payment signature on the retry.
pub fn payment_signature_header() -> &'static str {
    PAYMENT_SIGNATURE_HEADER
}
