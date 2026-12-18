//! Runnable example: charge for one route with the route table and the gate.
//!
//! ```text
//! cargo run --example paid_route
//! ```
//!
//! No network: the facilitator is the offline mock and the signer is a stub
//! that only wraps the receipt. A real service supplies an HTTP facilitator
//! and an Ed25519 signer.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use tollway_sdk::cache::InMemorySettlementCache;
use tollway_sdk::facilitator::MockFacilitator;
use tollway_sdk::gate::{PaywallDeps, PaywallGate, ReceiptSigner, TollwayRequest};
use tollway_sdk::route_table::{RouteConfig, RouteTable};
use tollway_sdk::telemetry::MemoryExporter;
use tollway_sdk::tower_gate::{outcome_response, Gate, GateOutcome, Paywall};

/// Wraps the receipt with a fixed key id. Not a signature: do not ship it.
struct DemoSigner;

impl ReceiptSigner for DemoSigner {
    fn sign(&self, body: &Value) -> Result<Value, String> {
        Ok(json!({
            "receipt": body,
            "signature": { "keyId": "demo", "algorithm": "none", "value": "demo" }
        }))
    }
}

fn request(url: &str, payment: Option<Value>) -> TollwayRequest {
    let headers = payment
        .map(|payload| {
            let payment = json!({ "x402Version": 2, "payload": payload, "accepted": {} });
            vec![(
                "payment-signature".to_string(),
                STANDARD.encode(payment.to_string()),
            )]
        })
        .unwrap_or_default();
    TollwayRequest {
        method: "GET".into(),
        url: url.into(),
        headers,
        body: None,
    }
}

fn main() {
    // One paid route: GET /premium costs 100 base units.
    let routes = BTreeMap::from([(
        "GET /premium".to_string(),
        RouteConfig {
            amount: "100".to_string(),
            asset: "C".to_string(),
            pay_to: "G".to_string(),
            network: "stellar:testnet".to_string(),
            resource: None,
            accepts: None,
        },
    )]);
    let table = RouteTable::new(routes).expect("valid route table");
    let exporter = MemoryExporter::new();

    // Every route shares one cache and one facilitator.
    let cache = Arc::new(InMemorySettlementCache::with_defaults());
    let facilitator = Arc::new(MockFacilitator);
    let gate = Gate::new(table, move |config| {
        let paywall = PaywallGate::new(
            config,
            PaywallDeps {
                cache: Arc::clone(&cache),
                facilitator: Arc::clone(&facilitator),
                signer: Box::new(DemoSigner),
            },
        )?;
        Ok(Arc::new(paywall) as Arc<dyn Paywall>)
    })
    .with_exporter(exporter.clone());

    // A route nobody charges for passes through.
    assert_eq!(gate.check(&request("/open", None)), GateOutcome::Free);
    println!("GET /open -> free (pass through)");

    // Unpaid: the real 402 challenge.
    let (status, headers, _) = outcome_response(&gate.check(&request("/premium", None)));
    println!("GET /premium (unpaid) -> {status}");
    for (name, value) in headers {
        println!("  {name}: {value}");
    }

    // Paid: verified, settled once, signed receipt handed to the handler.
    let payment = json!({ "transaction": "demo-transaction" });
    match gate.check(&request("/premium", Some(payment.clone()))) {
        GateOutcome::Paid(receipt) => println!(
            "GET /premium (paid) -> 200 resource={} amount={} id={}",
            receipt.resource, receipt.amount, receipt.payment_id
        ),
        other => println!("GET /premium (paid) -> {other:?}"),
    }

    // The same payment again is answered with the one settled receipt.
    match gate.check(&request("/premium", Some(payment))) {
        GateOutcome::Paid(receipt) => println!("replay -> same receipt id={}", receipt.payment_id),
        other => println!("replay -> {other:?}"),
    }

    for metric in exporter.metrics() {
        println!("metric {} = {}", metric.name, metric.value);
    }
}
