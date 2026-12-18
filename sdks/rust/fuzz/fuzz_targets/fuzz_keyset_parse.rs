//! Fuzz key-set parse. No input may panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tollway_sdk::keyset::KeySet;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(set) = KeySet::parse_str(text) {
        let _ = set.len();
    }
});
