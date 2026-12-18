//! Runnable example: charge for one route with the gate and route table.
//!
//! ```ignore
//! cargo run --example paid_route
//! ```
//!
//! No network: the gate is exercised in-process.

use std::collections::BTreeMap;

use tollway_sdk::route_table::{RouteConfig, RouteTable};
use tollway_sdk::telemetry::{record_payment, MemoryExporter, PaymentOutcome};
use tollway_sdk::tower_gate::{outcome_response, Gate, GateOutcome};

fn main() {
    // One paid route: GET /premium costs 100 USDC.
    let routes = BTreeMap::from([(
        "GET /premium".to_string(),
        RouteConfig {
            amount: "100".to_string(),
            asset: "USDC".to_string(),
            pay_to: "PAYEE".to_string(),
            network: "stellar".to_string(),
            resource: None,
            accepts: None,
        },
    )]);
    let table = RouteTable::new(routes).expect("valid route table");
    let exporter = MemoryExporter::new();
    let gate = Gate::with_route_table(table).with_exporter(exporter.clone());

    // Free path: unmatched requests pass through.
    let free = gate.check("GET", "/open", None);
    assert_eq!(free, GateOutcome::Free);
    println!("GET /open -> free (pass through)");

    // Unpaid: 402 with a challenge.
    let unpaid = gate.check("GET", "/premium", None);
    let (status, headers, body) = outcome_response(&unpaid);
    println!("GET /premium (unpaid) -> {status} {body}");
    for (k, v) in &headers {
        println!("  {k}: {v}");
    }

    // Paid: receipt verified and handed to the handler.
    let header = "receipt resource=/premium amount=100 asset=USDC";
    let paid = gate.check("GET", "/premium", Some(header));
    match &paid {
        GateOutcome::Paid(receipt) => {
            println!(
                "GET /premium (paid) -> 200 receipt resource={} amount={}",
                receipt.resource, receipt.amount
            );
            record_payment(&exporter, PaymentOutcome::Settled, "exact", "USDC", 0.01);
        }
        other => println!("GET /premium (paid) -> {other:?}"),
    }

    // Replay is 409.
    let replay = gate.check("GET", "/premium", Some(header));
    let (status, _, body) = outcome_response(&replay);
    println!("GET /premium (replay) -> {status} {body}");

    // Telemetry names match the TS/Python packages.
    for span in exporter.spans() {
        println!("span {}", span.name);
    }
    for metric in exporter.metrics() {
        println!("metric {} = {}", metric.name, metric.value);
    }
}
