//! Behaviour tests for the public API of the Rust SDK.

use base64::{
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL},
    Engine,
};
use ed25519_dalek::{Signature, SigningKey, Verifier};
use serde_json::{json, Value};
use tollway_sdk::mpp_channel::{voucher_header, ChannelClient, OpenChannelParams};
use tollway_sdk::mpp_charge::{
    authorization_header, build_sac_transfer_credential, check_challenge, parse_challenge,
};
use tollway_sdk::receipt_store::{ReceiptFilter, SqliteReceiptStore, MAX_PAGE_SIZE};
use tollway_sdk::x402::{
    build_exact_payload, decode_payment_required, encode_payment_signature, select_requirement,
    ApprovedOffer, Ed25519AuthSigner, PaymentRequired,
};
use tollway_sdk::{parse_amount, Error};

const PAYEE: &str = "GPAYEEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const ASSET: &str = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
const NETWORK: &str = "stellar:testnet";
const SEED: [u8; 32] = [7; 32];

fn approved(max_amount: u128) -> ApprovedOffer {
    ApprovedOffer {
        asset: ASSET.into(),
        pay_to: PAYEE.into(),
        network: NETWORK.into(),
        max_amount,
    }
}

// Amounts -------------------------------------------------------------------

#[test]
fn amounts_are_digits_only() {
    assert_eq!(parse_amount("0").unwrap(), 0);
    assert_eq!(parse_amount("10000000").unwrap(), 10_000_000);
    assert_eq!(parse_amount(&u128::MAX.to_string()).unwrap(), u128::MAX);
    for bad in [
        "", "-1", "+1", " 1", "1 ", "1.0", "1e3", "0x10", "1_000", "١٢٣", "NaN",
    ] {
        assert!(
            matches!(parse_amount(bad), Err(Error::InvalidAmount(_))),
            "{bad:?}"
        );
    }
    let too_big = format!("{}0", u128::MAX);
    assert!(matches!(
        parse_amount(&too_big),
        Err(Error::InvalidAmount(_))
    ));
}

// x402 ----------------------------------------------------------------------

fn requirement(overrides: Value) -> Value {
    let mut base = json!({
        "scheme": "exact",
        "network": NETWORK,
        "asset": ASSET,
        "amount": "10000",
        "payTo": PAYEE,
        "maxTimeoutSeconds": 60,
    });
    for (key, value) in overrides.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

fn required(accepts: Vec<Value>) -> PaymentRequired {
    let body = json!({"x402Version": 2, "resource": {"url": "https://api.example.test/q"}, "accepts": accepts});
    decode_payment_required(&B64.encode(body.to_string())).unwrap()
}

#[test]
fn a_payment_required_header_round_trips() {
    let header = B64.encode(
        json!({"x402Version": 2, "resource": {"url": "/q"}, "accepts": [requirement(json!({}))]})
            .to_string(),
    );
    let parsed = decode_payment_required(&format!("  {header}\n")).unwrap();
    assert_eq!(parsed.x402_version, 2);
    assert_eq!(parsed.accepts[0].amount, "10000");
}

#[test]
fn a_malformed_payment_required_header_is_refused() {
    assert!(matches!(
        decode_payment_required("***"),
        Err(Error::Base64(_))
    ));
    assert!(matches!(
        decode_payment_required(&B64.encode("not json")),
        Err(Error::InvalidHeader(_))
    ));
    let missing = B64.encode(json!({"x402Version": 2}).to_string());
    assert!(matches!(
        decode_payment_required(&missing),
        Err(Error::InvalidHeader(_))
    ));
}

#[test]
fn the_first_requirement_that_matches_the_approved_offer_is_chosen() {
    let required = required(vec![
        requirement(json!({"amount": "50000"})),
        requirement(json!({"amount": "9000"})),
        requirement(json!({"amount": "10000"})),
    ]);
    let chosen = select_requirement(&required, &approved(10_000)).unwrap();
    assert_eq!(chosen.amount, "9000");
}

#[test]
fn a_requirement_that_differs_from_the_approved_offer_is_never_chosen() {
    let cases = [
        ("scheme", json!({"scheme": "upto"})),
        (
            "asset",
            json!({"asset": "CBOGUSXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"}),
        ),
        (
            "payee",
            json!({"payTo": "GEVILXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"}),
        ),
        ("network", json!({"network": "stellar:pubnet"})),
        ("amount", json!({"amount": "10001"})),
    ];
    for (name, change) in cases {
        let required = required(vec![requirement(change)]);
        assert!(
            matches!(
                select_requirement(&required, &approved(10_000)),
                Err(Error::NoRequirement(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn a_requirement_with_a_bad_amount_is_an_error_not_a_match() {
    let required = required(vec![requirement(json!({"amount": "-5"}))]);
    assert!(matches!(
        select_requirement(&required, &approved(10_000)),
        Err(Error::InvalidAmount(_))
    ));
}

#[test]
fn the_payload_signs_the_digest_of_the_preimage_and_carries_the_accepted_terms() {
    let required = required(vec![requirement(json!({}))]);
    let chosen = select_requirement(&required, &approved(10_000)).unwrap();
    let signer = Ed25519AuthSigner::new(
        SEED,
        "GAGENTXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
    );
    let preimage = b"a preimage built by the caller";
    let payload = build_exact_payload(&signer, &required, &chosen, preimage, 123).unwrap();

    assert_eq!(payload.accepted, chosen);
    let auth = &payload.payload["authorization"];
    assert_eq!(auth["to"], PAYEE);
    assert_eq!(auth["amount"], "10000");
    assert_eq!(auth["expirationLedger"], 123);

    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(preimage);
    assert_eq!(auth["preimageSha256"].as_str().unwrap().len(), 64);
    let signature = B64.decode(auth["signature"].as_str().unwrap()).unwrap();
    let signature = Signature::from_slice(&signature).unwrap();
    SigningKey::from_bytes(&SEED)
        .verifying_key()
        .verify(&digest, &signature)
        .expect("the signature verifies against the digest");

    let header = encode_payment_signature(&payload).unwrap();
    let decoded: Value = serde_json::from_slice(&B64.decode(header).unwrap()).unwrap();
    assert_eq!(decoded["accepted"]["payTo"], PAYEE);
}

// MPP charge -----------------------------------------------------------------

fn challenge_header(request: Value, method: &str, intent: &str) -> String {
    format!(
        "Payment id=\"abc\", realm=\"api, example\", method=\"{method}\", intent=\"{intent}\", request=\"{}\"",
        B64_URL.encode(request.to_string())
    )
}

fn charge_request() -> Value {
    json!({
        "amount": "10000",
        "currency": ASSET,
        "recipient": PAYEE,
        "methodDetails": {"network": NETWORK},
    })
}

#[test]
fn a_charge_challenge_parses_with_quoted_commas_and_the_mppx_request_encoding() {
    let challenge =
        parse_challenge(&challenge_header(charge_request(), "stellar", "charge")).unwrap();
    assert_eq!(challenge.id, "abc");
    assert_eq!(challenge.realm, "api, example");
    assert_eq!(challenge.request.asset, ASSET);
    assert_eq!(challenge.request.amount, "10000");
}

#[test]
fn a_malformed_challenge_is_refused() {
    assert!(parse_challenge("Bearer realm=\"x\"").is_err());
    assert!(parse_challenge("Payment id=\"a\"").is_err());
    let no_id = format!(
        "Payment request=\"{}\"",
        B64_URL.encode(charge_request().to_string())
    );
    assert!(parse_challenge(&no_id).is_err());
    let bad_amount = json!({"amount": "1.5", "currency": ASSET, "recipient": PAYEE});
    assert!(parse_challenge(&challenge_header(bad_amount, "stellar", "charge")).is_err());
}

#[test]
fn a_challenge_is_checked_against_the_approved_offer_before_signing() {
    let ok = parse_challenge(&challenge_header(charge_request(), "stellar", "charge")).unwrap();
    check_challenge(&ok, &approved(10_000)).unwrap();

    let mut other = charge_request();
    other["recipient"] = json!("GEVILXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX");
    let mut other_asset = charge_request();
    other_asset["currency"] = json!("CBOGUSXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX");
    let mut other_network = charge_request();
    other_network["methodDetails"] = json!({"network": "stellar:pubnet"});
    let mut no_network = charge_request();
    no_network.as_object_mut().unwrap().remove("methodDetails");
    let mut dear = charge_request();
    dear["amount"] = json!("10001");

    for (name, request, method, intent) in [
        ("payee", other, "stellar", "charge"),
        ("asset", other_asset, "stellar", "charge"),
        ("network", other_network, "stellar", "charge"),
        ("no network", no_network, "stellar", "charge"),
        ("amount", dear, "stellar", "charge"),
        ("method", charge_request(), "tempo", "charge"),
        ("intent", charge_request(), "stellar", "channel"),
    ] {
        let challenge = parse_challenge(&challenge_header(request, method, intent)).unwrap();
        assert!(
            check_challenge(&challenge, &approved(10_000)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn the_credential_names_the_challenge_and_never_the_key() {
    let challenge =
        parse_challenge(&challenge_header(charge_request(), "stellar", "charge")).unwrap();
    let signer = Ed25519AuthSigner::new(
        SEED,
        "GAGENTXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
    );
    let credential = build_sac_transfer_credential(&signer, &challenge, b"preimage", 99).unwrap();
    assert_eq!(credential.challenge_id, "abc");
    assert_eq!(credential.payload["to"], PAYEE);
    let header = authorization_header(&credential).unwrap();
    assert!(header.starts_with("Payment "));
    let decoded = B64.decode(header.trim_start_matches("Payment ")).unwrap();
    let text = String::from_utf8(decoded).unwrap();
    assert!(
        !text.contains(&B64.encode(SEED)),
        "the seed is not in the credential"
    );
}

// MPP channel ------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn channel(deposit: &str) -> ChannelClient {
    let key = SigningKey::from_bytes(&SEED).verifying_key();
    ChannelClient::open(
        OpenChannelParams {
            channel_id: "CCHANNELXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX".into(),
            from: "GFUNDERXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX".into(),
            to: PAYEE.into(),
            asset: ASSET.into(),
            deposit: deposit.into(),
            commitment_key_hex: hex(key.as_bytes()),
        },
        SEED,
    )
    .unwrap()
}

#[test]
fn opening_a_channel_needs_the_matching_commitment_key() {
    let params = OpenChannelParams {
        channel_id: "C".into(),
        from: "G".into(),
        to: "G".into(),
        asset: ASSET.into(),
        deposit: "100".into(),
        commitment_key_hex: hex(&[1; 32]),
    };
    assert!(matches!(
        ChannelClient::open(params.clone(), SEED),
        Err(Error::Channel(_))
    ));
    for bad in ["abc", "zz", &hex(&[1; 31])] {
        let mut p = params.clone();
        p.commitment_key_hex = bad.into();
        assert!(ChannelClient::open(p, SEED).is_err(), "{bad}");
    }
}

#[test]
fn vouchers_rise_by_exactly_the_increment_and_carry_a_real_signature() {
    let mut client = channel("100000");
    let first = client
        .sign_commitment(10_000, 10_000, b"commitment one")
        .unwrap();
    let second = client
        .sign_commitment(10_000, 20_000, b"commitment two")
        .unwrap();
    assert_eq!((first.sequence, second.sequence), (1, 2));
    assert_eq!(second.cumulative_amount, "20000");

    let signature = Signature::from_slice(&B64.decode(&second.signature).unwrap()).unwrap();
    SigningKey::from_bytes(&SEED)
        .verifying_key()
        .verify(b"commitment two", &signature)
        .expect("the voucher signature verifies");

    let header = voucher_header(&second).unwrap();
    assert!(header.starts_with("Payment "));
}

#[test]
fn a_voucher_that_would_overspend_or_skip_is_refused_without_changing_state() {
    let mut client = channel("25000");
    client.sign_commitment(10_000, 10_000, b"one").unwrap();
    for (increment, new_cumulative, why) in [
        (0, 10_000, "zero increment"),
        (10_000, 30_000, "skips ahead"),
        (10_000, 10_000, "does not rise"),
        (10_000, 5_000, "goes down"),
        (u128::MAX, u128::MAX, "overflows"),
        (20_000, 30_000, "exceeds the deposit"),
    ] {
        assert!(
            matches!(
                client.sign_commitment(increment, new_cumulative, b"x"),
                Err(Error::Channel(_))
            ),
            "{why}"
        );
    }
    // The state did not move: the next valid voucher is still sequence 2.
    let next = client.sign_commitment(10_000, 20_000, b"two").unwrap();
    assert_eq!(next.sequence, 2);
}

#[test]
fn closing_uses_the_last_voucher_and_ends_the_channel() {
    let mut client = channel("100000");
    assert!(matches!(client.close(), Err(Error::Channel(_))));
    let last = client.sign_commitment(10_000, 10_000, b"one").unwrap();
    let close = client.close().unwrap();
    assert_eq!(close.cumulative_amount, "10000");
    assert_eq!(close.signature, last.signature);
    assert!(matches!(
        client.sign_commitment(10_000, 20_000, b"two"),
        Err(Error::Channel(_))
    ));
}

// Receipt store -----------------------------------------------------------------

fn receipt(n: u32, payee: &str, asset: &str, model: &str, amount: &str, at: &str) -> Value {
    json!({
        "receipt": {
            "version": 1,
            "id": format!("r{n:04}"),
            "payer": "GPAYER",
            "payee": payee,
            "amount": amount,
            "asset": asset,
            "resource": format!("/r/{n}"),
            "model": model,
            "settlement": {"kind": "transaction", "txHash": format!("tx{n}")},
            "network": "testnet",
            "issuedAt": at,
        },
        "signature": {"keyId": "k", "algorithm": "Ed25519", "value": "c2ln"},
    })
}

fn filled() -> SqliteReceiptStore {
    let store = SqliteReceiptStore::open(":memory:").unwrap();
    store
        .insert(receipt(
            1,
            "GA",
            "USDC",
            "x402",
            "100",
            "2026-12-17T10:00:00.000Z",
        ))
        .unwrap();
    store
        .insert(receipt(
            2,
            "GB",
            "USDC",
            "mpp-charge",
            "200",
            "2026-12-17T11:00:00.000Z",
        ))
        .unwrap();
    store
        .insert(receipt(
            3,
            "GA",
            "USDC",
            "x402",
            "300",
            "2026-12-17T12:00:00.000Z",
        ))
        .unwrap();
    store
        .insert(receipt(
            4,
            "GA",
            "XLM",
            "x402",
            "400",
            "2026-12-17T12:00:00.000Z",
        ))
        .unwrap();
    store
}

fn ids(page: &tollway_sdk::receipt_store::QueryPage) -> Vec<&str> {
    page.items.iter().map(|r| r.id.as_str()).collect()
}

#[test]
fn a_signed_receipt_round_trips_through_the_store() {
    let store = SqliteReceiptStore::open(":memory:").unwrap();
    let original = receipt(1, "GA", "USDC", "x402", "100", "2026-12-17T10:00:00.000Z");
    store.insert(original.clone()).unwrap();
    let stored = store.get("r0001").unwrap().unwrap();
    assert_eq!(stored.receipt, original);
    assert_eq!(stored.payee, "GA");
    assert!(store.get("missing").unwrap().is_none());
}

#[test]
fn only_a_well_formed_signed_receipt_is_stored() {
    let store = SqliteReceiptStore::open(":memory:").unwrap();
    let mut no_signature = receipt(1, "GA", "USDC", "x402", "100", "2026-12-17T10:00:00.000Z");
    no_signature.as_object_mut().unwrap().remove("signature");
    let mut bad_amount = receipt(2, "GA", "USDC", "x402", "1.5", "2026-12-17T10:00:00.000Z");
    bad_amount["receipt"]["amount"] = json!("1.5");
    let mut no_id = receipt(3, "GA", "USDC", "x402", "100", "2026-12-17T10:00:00.000Z");
    no_id["receipt"].as_object_mut().unwrap().remove("id");
    let flat = json!({"id": "r1", "issuedAt": "t", "payee": "p", "asset": "a", "model": "m",
        "resource": "r", "network": "n", "payer": "p", "amount": "1"});
    for (name, bad) in [
        ("no signature", no_signature),
        ("bad amount", bad_amount),
        ("no id", no_id),
        ("flat", flat),
    ] {
        assert!(
            matches!(store.insert(bad), Err(Error::CorruptReceipt(_))),
            "{name}"
        );
    }
}

#[test]
fn inserting_the_same_receipt_twice_leaves_one() {
    let store = filled();
    store
        .insert(receipt(
            1,
            "GA",
            "USDC",
            "x402",
            "100",
            "2026-12-17T10:00:00.000Z",
        ))
        .unwrap();
    assert_eq!(
        store
            .query(&ReceiptFilter::default(), None, None)
            .unwrap()
            .items
            .len(),
        4
    );
}

#[test]
fn queries_are_newest_first_with_the_id_as_tiebreak() {
    let page = filled()
        .query(&ReceiptFilter::default(), None, None)
        .unwrap();
    assert_eq!(ids(&page), ["r0004", "r0003", "r0002", "r0001"]);
    assert!(page.next_cursor.is_none());
}

#[test]
fn filters_narrow_the_result_and_hostile_values_change_nothing() {
    let store = filled();
    let by = |filter: ReceiptFilter| store.query(&filter, None, None).unwrap();
    let payee = |p: &str| ReceiptFilter {
        payee: Some(p.into()),
        ..Default::default()
    };
    assert_eq!(ids(&by(payee("GA"))), ["r0004", "r0003", "r0001"]);
    assert_eq!(
        ids(&by(ReceiptFilter {
            asset: Some("XLM".into()),
            ..Default::default()
        })),
        ["r0004"]
    );
    assert_eq!(
        ids(&by(ReceiptFilter {
            model: Some("mpp-charge".into()),
            ..Default::default()
        })),
        ["r0002"]
    );
    assert_eq!(
        ids(&by(ReceiptFilter {
            resource: Some("/r/3".into()),
            ..Default::default()
        })),
        ["r0003"]
    );
    assert_eq!(
        ids(&by(ReceiptFilter {
            from: Some("2026-12-17T11:00:00.000Z".into()),
            to: Some("2026-12-17T12:00:00.000Z".into()),
            ..Default::default()
        })),
        ["r0004", "r0003", "r0002"]
    );
    assert!(by(payee("G'; DROP TABLE receipts; --")).items.is_empty());
    assert_eq!(by(ReceiptFilter::default()).items.len(), 4);
}

#[test]
fn pagination_visits_every_receipt_once() {
    let store = SqliteReceiptStore::open(":memory:").unwrap();
    for n in 1..=7 {
        store
            .insert(receipt(
                n,
                "GA",
                "USDC",
                "x402",
                "1",
                &format!("2026-12-17T10:{n:02}:00.000Z"),
            ))
            .unwrap();
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = store
            .query(&ReceiptFilter::default(), Some(3), cursor.as_deref())
            .unwrap();
        seen.extend(page.items.iter().map(|r| r.id.clone()));
        pages += 1;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(
        seen,
        ["r0007", "r0006", "r0005", "r0004", "r0003", "r0002", "r0001"]
    );
}

#[test]
fn a_cursor_the_store_did_not_make_is_refused() {
    let store = filled();
    let forged = B64_URL.encode(r#"{"issuedAt":"","id":"x"}"#);
    let extra = B64_URL.encode("[1,2]");
    for bad in ["", "!!!", "e30", &forged, &extra] {
        assert!(
            matches!(
                store.query(&ReceiptFilter::default(), None, Some(bad)),
                Err(Error::InvalidCursor(_))
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn page_size_is_clamped() {
    let page = filled()
        .query(&ReceiptFilter::default(), Some(0), None)
        .unwrap();
    assert_eq!(page.items.len(), 1);
    let page = filled()
        .query(&ReceiptFilter::default(), Some(MAX_PAGE_SIZE * 10), None)
        .unwrap();
    assert_eq!(page.items.len(), 4);
}

#[test]
fn the_store_survives_a_restart_and_refuses_a_newer_schema() {
    let dir = std::env::temp_dir().join(format!("tollway-rust-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("agent.db");
    let path = path.to_str().unwrap();
    {
        let store = SqliteReceiptStore::open(path).unwrap();
        store
            .insert(receipt(
                1,
                "GA",
                "USDC",
                "x402",
                "100",
                "2026-12-17T10:00:00.000Z",
            ))
            .unwrap();
    }
    let reopened = SqliteReceiptStore::open(path).unwrap();
    assert!(reopened.get("r0001").unwrap().is_some());
    drop(reopened);

    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE schema_version SET version = 99", [])
        .unwrap();
    drop(conn);
    assert!(matches!(
        SqliteReceiptStore::open(path),
        Err(Error::CorruptReceipt(_))
    ));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_damaged_row_is_an_error_and_not_a_partial_receipt() {
    let dir = std::env::temp_dir().join(format!("tollway-rust-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("agent.db");
    let path = path.to_str().unwrap();
    let store = SqliteReceiptStore::open(path).unwrap();
    store
        .insert(receipt(
            1,
            "GA",
            "USDC",
            "x402",
            "100",
            "2026-12-17T10:00:00.000Z",
        ))
        .unwrap();
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE receipts SET receipt = 'not json'", [])
        .unwrap();
    assert!(matches!(store.get("r0001"), Err(Error::CorruptReceipt(_))));
    assert!(matches!(
        store.query(&ReceiptFilter::default(), None, None),
        Err(Error::CorruptReceipt(_))
    ));
    drop(conn);
    std::fs::remove_dir_all(&dir).ok();
}
