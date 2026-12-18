//! Fuzz MPP `WWW-Authenticate: Payment` challenge parse. No input may panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tollway_sdk::mpp_charge::{check_challenge, parse_challenge};
use tollway_sdk::x402::ApprovedOffer;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(challenge) = parse_challenge(text) else {
        return;
    };
    let approved = ApprovedOffer {
        asset: challenge.request.asset.clone(),
        pay_to: challenge.request.recipient.clone(),
        network: challenge
            .request
            .method_details
            .as_ref()
            .and_then(|d| d.network.clone())
            .unwrap_or_default(),
        max_amount: u128::MAX,
    };
    let _ = check_challenge(&challenge, &approved);
});
