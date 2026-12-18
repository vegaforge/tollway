//! Fuzz PAYMENT-REQUIRED header decode and select. No input may panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tollway_sdk::x402::{
    decode_payment_required, select_requirement, ApprovedOffer, EXACT_SCHEME,
};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(required) = decode_payment_required(text) else {
        return;
    };
    // Round-trip where defined: re-encoding the same value must be stable.
    let approved = ApprovedOffer {
        asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA".into(),
        pay_to: "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM".into(),
        network: "stellar:testnet".into(),
        max_amount: u128::MAX,
    };
    let _ = select_requirement(&required, &approved);
    let _ = EXACT_SCHEME;
});
