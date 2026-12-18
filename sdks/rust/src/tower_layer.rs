//! Tower `Layer` for the Tollway gate.
//!
//! The layer hands each request to [`Gate::check`]. A free route and a paid
//! one reach the inner service; anything else is answered here. The layer
//! calls the facilitator through the gate, which blocks: run the service where
//! blocking is acceptable.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tower::{Layer, Service};

use crate::gate::TollwayRequest;
use crate::tower_gate::{outcome_response, BufferedBody, Gate, GateOutcome, Receipt};
use crate::{Error, Result};

/// Layer that puts the gate in front of any tower service.
#[derive(Clone)]
pub struct GateLayer {
    gate: Gate,
}

impl GateLayer {
    pub fn new(gate: Gate) -> Self {
        Self { gate }
    }
}

impl<S> Layer<S> for GateLayer {
    type Service = GateService<S>;
    fn layer(&self, inner: S) -> Self::Service {
        GateService {
            inner,
            gate: self.gate.clone(),
        }
    }
}

/// Service produced by [`GateLayer`]. `Clone` when the inner service is.
#[derive(Clone)]
pub struct GateService<S> {
    inner: S,
    gate: Gate,
}

/// The request the layer passes on to the inner service.
#[derive(Debug, Clone)]
pub struct GateRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The body, buffered once so the gate and the handler both see it.
    pub body: BufferedBody,
    /// Set on a paid route once the gate has settled the payment.
    pub receipt: Option<Receipt>,
}

/// What the inner service returns, and what the layer sends the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The `Receipt` extractor for handlers.
///
/// Errors when the route was not paid, so using it on a free route is
/// visible instead of silently empty.
pub fn extract_receipt(request: &GateRequest) -> Result<&Receipt> {
    request
        .receipt
        .as_ref()
        .ok_or_else(|| Error::Gate("Receipt extractor used on an unpaid route".to_string()))
}

impl<S, ReqBody> Service<(GateRequest, ReqBody)> for GateService<S>
where
    S: Service<(GateRequest, ReqBody), Response = GateResponse> + Clone + Send + 'static,
    S::Future: Send + 'static,
    ReqBody: Send + 'static,
{
    type Response = GateResponse;
    type Error = S::Error;
    type Future =
        Pin<Box<dyn Future<Output = std::result::Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<std::result::Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, (request, body): (GateRequest, ReqBody)) -> Self::Future {
        // Call the service that was made ready, and leave a fresh clone in its
        // place: calling a clone that was never polled ready breaks services
        // that reserve capacity in `poll_ready`.
        let clone = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, clone);
        let gate = self.gate.clone();

        Box::pin(async move {
            let tollway_request = TollwayRequest {
                method: request.method.clone(),
                url: request.url.clone(),
                headers: request.headers.clone(),
                body: if request.body.bytes.is_empty() {
                    None
                } else {
                    Some(request.body.bytes.clone())
                },
            };
            let outcome = gate.check(&tollway_request);
            match outcome {
                GateOutcome::Free => inner.call((request, body)).await,
                GateOutcome::Paid(receipt) => {
                    let forwarded = GateRequest {
                        receipt: Some(receipt.clone()),
                        ..request
                    };
                    let mut response = inner.call((forwarded, body)).await?;
                    let (_, headers, _) = outcome_response(&GateOutcome::Paid(receipt));
                    response.headers.extend(headers);
                    Ok(response)
                }
                GateOutcome::Respond(parts) => Ok(GateResponse {
                    status: parts.status,
                    headers: parts.headers,
                    body: parts.body,
                }),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::InMemorySettlementCache;
    use crate::facilitator::MockFacilitator;
    use crate::gate::{PaywallDeps, PaywallGate, ReceiptSigner};
    use crate::route_table::{RouteConfig, RouteTable};
    use crate::tower_gate::Paywall;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;
    use std::convert::Infallible;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::task::{Wake, Waker};

    struct StubSigner;

    impl ReceiptSigner for StubSigner {
        fn sign(&self, body: &Value) -> std::result::Result<Value, String> {
            Ok(json!({
                "receipt": body,
                "signature": { "keyId": "k", "algorithm": "Ed25519", "value": "c2ln" }
            }))
        }
    }

    struct Noop;

    impl Wake for Noop {
        fn wake(self: Arc<Self>) {}
    }

    /// Runs a future that never waits on anything else to completion.
    fn block_on<F: Future>(future: F) -> F::Output {
        let waker = Waker::from(Arc::new(Noop));
        let mut cx = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                return value;
            }
        }
    }

    /// The handler: records how often it ran and whether it saw a receipt.
    #[derive(Clone, Default)]
    struct Handler {
        runs: Arc<AtomicUsize>,
    }

    impl Service<(GateRequest, ())> for Handler {
        type Response = GateResponse;
        type Error = Infallible;
        type Future = std::future::Ready<std::result::Result<GateResponse, Infallible>>;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<std::result::Result<(), Infallible>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, (request, _): (GateRequest, ())) -> Self::Future {
            self.runs.fetch_add(1, Ordering::SeqCst);
            let body = match extract_receipt(&request) {
                Ok(receipt) => receipt.resource.clone().into_bytes(),
                Err(_) => b"free".to_vec(),
            };
            std::future::ready(Ok(GateResponse {
                status: 200,
                headers: vec![],
                body,
            }))
        }
    }

    fn service() -> (GateService<Handler>, Arc<AtomicUsize>) {
        let route = RouteConfig {
            amount: "100".into(),
            asset: "C".into(),
            pay_to: "G".into(),
            network: "stellar:testnet".into(),
            resource: None,
            accepts: None,
        };
        let table = RouteTable::new(BTreeMap::from([("GET /paid".to_string(), route)])).unwrap();
        let cache = Arc::new(InMemorySettlementCache::with_defaults());
        let gate = Gate::new(table, move |config| {
            let gate = PaywallGate::new(
                config,
                PaywallDeps {
                    cache: Arc::clone(&cache),
                    facilitator: MockFacilitator,
                    signer: Box::new(StubSigner),
                },
            )?;
            Ok(Arc::new(gate) as Arc<dyn Paywall>)
        });
        let handler = Handler::default();
        let runs = Arc::clone(&handler.runs);
        (GateLayer::new(gate).layer(handler), runs)
    }

    fn request(url: &str, payment: Option<&str>) -> GateRequest {
        GateRequest {
            method: "GET".into(),
            url: url.into(),
            headers: payment
                .map(|value| vec![("payment-signature".to_string(), value.to_string())])
                .unwrap_or_default(),
            body: BufferedBody::default(),
            receipt: None,
        }
    }

    fn payment(tx: &str) -> String {
        use base64::{engine::general_purpose::STANDARD, Engine};
        STANDARD.encode(
            json!({ "x402Version": 2, "payload": { "transaction": tx }, "accepted": {} })
                .to_string(),
        )
    }

    #[test]
    fn a_free_route_reaches_the_handler() {
        let (mut service, runs) = service();
        let response = block_on(service.call((request("/open", None), ()))).unwrap();
        assert_eq!((response.status, response.body), (200, b"free".to_vec()));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_unpaid_request_never_reaches_the_handler() {
        let (mut service, runs) = service();
        let response = block_on(service.call((request("/paid", None), ()))).unwrap();
        assert_eq!(response.status, 402);
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_forged_header_never_reaches_the_handler() {
        let (mut service, runs) = service();
        let forged = request("/paid", Some("resource=/paid amount=100 asset=C"));
        let response = block_on(service.call((forged, ()))).unwrap();
        assert_ne!(response.status, 200);
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_paid_request_reaches_the_handler_with_its_receipt_and_header() {
        let (mut service, runs) = service();
        let response =
            block_on(service.call((request("/paid", Some(&payment("tx-1"))), ()))).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"/paid".to_vec());
        assert!(response
            .headers
            .iter()
            .any(|(name, _)| name == crate::tower_gate::RECEIPT_HEADER));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_extractor_errors_on_a_route_that_was_not_paid() {
        let error = extract_receipt(&request("/open", None)).unwrap_err();
        assert!(error
            .to_string()
            .contains("Receipt extractor used on an unpaid route"));
    }
}
