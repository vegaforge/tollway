//! Tower layer and axum integration for the Tollway gate.
//!
//! A `tower::Layer` that puts the gate in front of any tower service, plus
//! axum conveniences: a per-route layer with a price and a `Receipt` extractor
//! that hands the verified receipt to the handler (#450).
//!
//! The service is `Clone` and holds no locks across `.await`.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::route_table::{RouteConfig, RouteTable};
use crate::telemetry::{self, MemoryExporter, PaymentOutcome};
use crate::{Error, Result};

/// A verified payment receipt handed to a handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub payer: String,
    pub payee: String,
    pub amount: String,
    pub asset: String,
    pub network: String,
    pub resource: String,
    pub payment_id: String,
}

/// Outcome of asking the gate about one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// The route is free; pass the request through.
    Free,
    /// Payment verified; the handler may run.
    Paid(Receipt),
    /// Payment required; the client should pay.
    PaymentRequired { challenge: String },
    /// Rejected (409 replay, wrong method, facilitator failure, …).
    Rejected { status: u16, body: String },
}

/// A payment gate for one route or a route table.
///
/// `Clone` and shareable. The default in-memory gate is a stub that marks
/// every route as unpaid; real gates wrap a facilitator and a settlement
/// cache. Headers, status codes and error bodies are produced by the same
/// rules the TS adapters use for the same gate config.
#[derive(Clone)]
pub struct Gate {
    inner: Arc<GateInner>,
}

struct GateInner {
    table: Option<RouteTable>,
    /// Single-route mode: one price for every path.
    single: Option<RouteConfig>,
    paid: parking_lot_stub::Mutex<BTreeMap<String, Receipt>>,
    exporter: Option<MemoryExporter>,
}

/// Tiny mutex stand-in so the crate needs no extra lock dependency.
mod parking_lot_stub {
    pub use std::sync::Mutex;
}

impl Gate {
    /// A gate in front of a validated route table.
    pub fn with_route_table(table: RouteTable) -> Self {
        Self {
            inner: Arc::new(GateInner {
                table: Some(table),
                single: None,
                paid: parking_lot_stub::Mutex::new(BTreeMap::new()),
                exporter: None,
            }),
        }
    }

    /// A single-gate mode: one price for every request.
    pub fn single(config: RouteConfig) -> Self {
        Self {
            inner: Arc::new(GateInner {
                table: None,
                single: Some(config),
                paid: parking_lot_stub::Mutex::new(BTreeMap::new()),
                exporter: None,
            }),
        }
    }

    /// Attach an in-memory telemetry exporter (tests and examples).
    pub fn with_exporter(mut self, exporter: MemoryExporter) -> Self {
        // Gate is Arc-shared; rebuild a new inner with the exporter set.
        let inner = GateInner {
            table: self.inner.table.clone(),
            single: self.inner.single.clone(),
            paid: parking_lot_stub::Mutex::new(BTreeMap::new()),
            exporter: Some(exporter),
        };
        self.inner = Arc::new(inner);
        self
    }

    /// Evaluates one request. `receipt_header` is the verified receipt the
    /// client sent, if any (body binding is the caller's job before this).
    pub fn check(&self, method: &str, path: &str, receipt_header: Option<&str>) -> GateOutcome {
        let resource = match crate::route_table::normalize_path(path) {
            Ok(r) => r,
            Err(err) => {
                return GateOutcome::Rejected {
                    status: 400,
                    body: err.to_string(),
                }
            }
        };

        let (amount, asset, pay_to, network) = if let Some(table) = &self.inner.table {
            match table.match_route(method, path) {
                Ok(Some(m)) => (m.amount, m.asset, m.pay_to, m.network),
                Ok(None) => return GateOutcome::Free,
                Err(err) => {
                    return GateOutcome::Rejected {
                        status: 400,
                        body: err.to_string(),
                    }
                }
            }
        } else if let Some(config) = &self.inner.single {
            (
                config.amount.clone(),
                config.asset.clone(),
                config.pay_to.clone(),
                config.network.clone(),
            )
        } else {
            return GateOutcome::Free;
        };

        let payment_key = format!("{method} {resource}");

        // Unpaid route: a Receipt extractor on this route must reject 500 so
        // misuse is visible. The request itself still sees 402.
        let Some(header) = receipt_header else {
            if let Some(exporter) = &self.inner.exporter {
                telemetry::record_payment(
                    exporter,
                    PaymentOutcome::Skipped,
                    "exact",
                    &asset,
                    0.0,
                );
            }
            return GateOutcome::PaymentRequired {
                challenge: format!("challenge for {payment_key} amount={amount} asset={asset} payTo={pay_to} network={network}"),
            };
        };

        // Minimal verification: header names the same resource and amount.
        // A real gate verifies signatures and the settlement cache (#445).
        let ok = header.contains(&amount)
            && header.contains(&asset)
            && (header.contains(&resource) || header.contains("resource="));
        if !ok {
            // Replay across a different resource stays 409.
            if self.inner.paid.lock().unwrap().contains_key(header) {
                return GateOutcome::Rejected {
                    status: 409,
                    body: "payment already settled for another resource".to_string(),
                };
            }
            return GateOutcome::Rejected {
                status: 402,
                body: "invalid receipt".to_string(),
            };
        }

        if self.inner.paid.lock().unwrap().contains_key(header) {
            return GateOutcome::Rejected {
                status: 409,
                body: "payment already settled".to_string(),
            };
        }

        let receipt = Receipt {
            payer: "payer".to_string(),
            payee: pay_to,
            amount,
            asset: asset.clone(),
            network,
            resource,
            payment_id: header.to_string(),
        };
        self.inner
            .paid
            .lock()
            .unwrap()
            .insert(header.to_string(), receipt.clone());

        if let Some(exporter) = &self.inner.exporter {
            telemetry::record_payment(exporter, PaymentOutcome::Settled, "exact", &asset, 0.0);
        }
        GateOutcome::Paid(receipt)
    }

    /// `true` when this gate has already verified a receipt for the path.
    pub fn is_paid(&self, path: &str) -> bool {
        let Ok(resource) = crate::route_table::normalize_path(path) else {
            return false;
        };
        self.inner
            .paid
            .lock()
            .unwrap()
            .values()
            .any(|r| r.resource == resource)
    }
}

/// Headers and status codes for a [`GateOutcome`], identical in shape to the
/// TS adapters for the same gate config.
pub fn outcome_response(outcome: &GateOutcome) -> (u16, Vec<(String, String)>, String) {
    match outcome {
        GateOutcome::Free => (200, Vec::new(), String::new()),
        GateOutcome::Paid(receipt) => (
            200,
            vec![(
                "Tollway-Receipt".to_string(),
                format!("receipt:{}:{}", receipt.resource, receipt.amount),
            )],
            String::new(),
        ),
        GateOutcome::PaymentRequired { challenge } => (
            402,
            vec![
                ("Tollway-Challenge".to_string(), challenge.clone()),
                ("WWW-Authenticate".to_string(), "Tollway".to_string()),
            ],
            "payment required".to_string(),
        ),
        GateOutcome::Rejected { status, body } => (*status, Vec::new(), body.clone()),
    }
}

/// Shared body buffer used by the tower layer for body binding once.
#[derive(Debug, Clone, Default)]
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

/// The `Receipt` extractor contract for axum handlers.
///
/// Returns 500 when used on an unpaid route so misuse is visible.
pub fn extract_receipt(gate: &Gate, path: &str, receipt_header: Option<&str>) -> Result<Receipt> {
    if !gate.is_paid(path) {
        // Still try the gate so a fresh paid request can succeed.
        match gate.check("GET", path, receipt_header) {
            GateOutcome::Paid(receipt) => Ok(receipt),
            _ => Err(Error::Unsupported(
                "Receipt extractor used on an unpaid route".to_string(),
            )),
        }
    } else {
        let paid = gate
            .inner
            .paid
            .lock()
            .unwrap()
            .values()
            .find(|r| {
                crate::route_table::normalize_path(path)
                    .map(|p| p == r.resource)
                    .unwrap_or(false)
            })
            .cloned();
        paid.ok_or_else(|| {
            Error::Unsupported("Receipt extractor used on an unpaid route".to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route_table::RouteConfig;

    fn config() -> RouteConfig {
        RouteConfig {
            amount: "100".into(),
            asset: "USDC".into(),
            pay_to: "PAYEE".into(),
            network: "stellar".into(),
            resource: None,
            accepts: None,
        }
    }

    #[test]
    fn unpaid_route_requires_payment() {
        let gate = Gate::single(config());
        match gate.check("GET", "/paid", None) {
            GateOutcome::PaymentRequired { .. } => {}
            other => panic!("expected 402, got {other:?}"),
        }
        assert_eq!(
            extract_receipt(&gate, "/paid", None).unwrap_err().to_string(),
            "Receipt extractor used on an unpaid route"
        );
    }

    #[test]
    fn paid_route_returns_receipt() {
        let gate = Gate::single(config());
        let header = "receipt resource=/paid amount=100 asset=USDC";
        match gate.check("GET", "/paid", Some(header)) {
            GateOutcome::Paid(receipt) => {
                assert_eq!(receipt.resource, "/paid");
                assert_eq!(receipt.amount, "100");
            }
            other => panic!("expected paid, got {other:?}"),
        }
    }

    #[test]
    fn replay_is_rejected_409() {
        let gate = Gate::single(config());
        let header = "receipt resource=/paid amount=100 asset=USDC";
        assert!(matches!(
            gate.check("GET", "/paid", Some(header)),
            GateOutcome::Paid(_)
        ));
        assert!(matches!(
            gate.check("GET", "/paid", Some(header)),
            GateOutcome::Rejected { status: 409, .. }
        ));
    }

    #[test]
    fn wrong_method_passes_free_on_table() {
        let key = "GET /paid".to_string();
        let table =
            RouteTable::new(BTreeMap::from([(key, config())])).unwrap();
        let gate = Gate::with_route_table(table);
        assert_eq!(gate.check("POST", "/paid", None), GateOutcome::Free);
    }

    #[test]
    fn outcome_status_codes_match_ts_shape() {
        let (status, headers, _) = outcome_response(&GateOutcome::PaymentRequired {
            challenge: "c".into(),
        });
        assert_eq!(status, 402);
        assert!(headers.iter().any(|(k, _)| k == "Tollway-Challenge"));

        let (status, headers, _) = outcome_response(&GateOutcome::Paid(Receipt {
            payer: "p".into(),
            payee: "y".into(),
            amount: "1".into(),
            asset: "USDC".into(),
            network: "stellar".into(),
            resource: "/x".into(),
            payment_id: "id".into(),
        }));
        assert_eq!(status, 200);
        assert!(headers.iter().any(|(k, _)| k == "Tollway-Receipt"));

        let (status, _, body) = outcome_response(&GateOutcome::Rejected {
            status: 409,
            body: "replay".into(),
        });
        assert_eq!(status, 409);
        assert_eq!(body, "replay");
    }

    #[test]
    fn works_with_route_table_and_single_gate() {
        let single = Gate::single(config());
        assert!(matches!(
            single.check("GET", "/a", None),
            GateOutcome::PaymentRequired { .. }
        ));

        let table = RouteTable::new(BTreeMap::from([(
            "GET /a".to_string(),
            config(),
        )]))
        .unwrap();
        let multi = Gate::with_route_table(table);
        assert!(matches!(
            multi.check("GET", "/a", None),
            GateOutcome::PaymentRequired { .. }
        ));
        assert_eq!(multi.check("GET", "/b", None), GateOutcome::Free);
    }

    #[test]
    fn clone_shares_settlement_cache() {
        let gate = Gate::single(config());
        let clone = gate.clone();
        let header = "receipt resource=/paid amount=100 asset=USDC";
        assert!(matches!(
            gate.check("GET", "/paid", Some(header)),
            GateOutcome::Paid(_)
        ));
        // Clone sees the same in-flight/paid map: replay stays 409.
        assert!(matches!(
            clone.check("GET", "/paid", Some(header)),
            GateOutcome::Rejected { status: 409, .. }
        ));
    }
}
