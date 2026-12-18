//! Fuzz policy load and evaluate. No input may panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use tollway_sdk::policy::{Policy, PolicyHistoryEntry, PolicyIntent};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Ok(policy) = Policy::load(&value) else {
        return;
    };
    // Round-trip: the loaded policy serialises and reloads.
    if let Ok(round_trip) = serde_json::to_value(&policy) {
        let _ = Policy::load(&round_trip);
    }
    let request = PolicyIntent {
        payee: "G".into(),
        resource: "/r".into(),
        amount: "1".into(),
        asset: "A".into(),
        model: "x402".into(),
    };
    let history: Vec<PolicyHistoryEntry> = Vec::new();
    let _ = policy.evaluate(&history, &request, "1970-01-01T00:00:00Z");
    let _ = policy.simulate(&history, &request, "1970-01-01T00:00:00Z");
});
