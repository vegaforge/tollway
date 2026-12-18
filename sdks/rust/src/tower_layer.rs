//! Tower `Layer` implementation for the Tollway gate.
//!
//! Generic over body types: the layer buffers the body once for body binding
//! and passes it on. The service is `Clone` and holds no locks across `.await`.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tower::{Layer, Service};

use crate::tower_gate::{outcome_response, BufferedBody, Gate, GateOutcome};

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

/// Minimal request view the gate needs from any framework.
#[derive(Debug, Clone)]
pub struct GateRequest {
    pub method: String,
    pub path: String,
    pub receipt_header: Option<String>,
    pub body: BufferedBody,
}

/// Minimal response view returned to the inner service or the client.
#[derive(Debug, Clone)]
pub struct GateResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// The original request body, buffered once for body binding and passed on.
    pub forwarded_body: BufferedBody,
}

impl GateResponse {
    pub fn from_outcome(outcome: &GateOutcome, body: BufferedBody) -> Self {
        let (status, headers, body_str) = outcome_response(outcome);
        Self {
            status,
            headers,
            body: body_str,
            forwarded_body: body,
        }
    }
}

impl<S, ReqBody> Service<(GateRequest, ReqBody)> for GateService<S>
where
    S: Service<(GateRequest, ReqBody), Response = GateResponse> + Clone + Send + 'static,
    S::Future: Send + 'static,
    ReqBody: Send + 'static,
{
    type Response = GateResponse;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, (request, body): (GateRequest, ReqBody)) -> Self::Future {
        // Buffer the body once for body binding, then pass it on.
        let buffered = request.body.clone();
        let gate = self.gate.clone();
        let method = request.method.clone();
        let path = request.path.clone();
        let receipt = request.receipt_header.clone();
        let mut inner = self.inner.clone();

        // No lock is held across this await: Gate::check is sync and the
        // settlement map is only locked inside it.
        Box::pin(async move {
            let outcome = gate.check(&method, &path, receipt.as_deref());
            match outcome {
                GateOutcome::Free => {
                    let req = GateRequest {
                        method,
                        path,
                        receipt_header: receipt,
                        body: buffered.clone(),
                    };
                    inner.call((req, body)).await
                }
                GateOutcome::Paid(receipt) => {
                    let req = GateRequest {
                        method,
                        path,
                        receipt_header: Some(receipt.payment_id.clone()),
                        body: buffered.clone(),
                    };
                    // Paid path still forwards the body so the handler can
                    // bind it; the response carries the receipt headers.
                    match inner.call((req, body)).await {
                        Ok(mut response) => {
                            let (status, headers, _) =
                                outcome_response(&GateOutcome::Paid(receipt));
                            response.status = status;
                            response.headers.extend(headers);
                            Ok(response)
                        }
                        Err(err) => Err(err),
                    }
                }
                other => Ok(GateResponse::from_outcome(&other, buffered)),
            }
        })
    }
}
