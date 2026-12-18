//! Fuzz signed receipt parse and verify. No input may panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use tollway_sdk::keyset::KeySet;
use tollway_sdk::receipt::{
    parse_signed_receipt_value, verify_signed_receipt, verify_receipt_log,
};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // Receipt log form: a JSON array.
    if let Ok(results) = verify_receipt_log(text, &KeySet::new()) {
        let _ = results.len();
        return;
    }
    // Single signed receipt, either raw JSON or a header value.
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Ok(receipt) = parse_signed_receipt_value(&value) {
            let keys = KeySet::new();
            let _ = verify_signed_receipt(&receipt, &keys);
        }
    }
});
