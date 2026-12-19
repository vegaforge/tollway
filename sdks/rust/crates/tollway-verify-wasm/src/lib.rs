#![forbid(unsafe_code)]

use serde_json::{json, Map, Value};
use std::str::FromStr;
use tollway_sdk::keyset::KeySet;
use tollway_sdk::receipt::{parse_signed_receipt_value, verify_signed_receipt_at};
use tollway_sdk::receipt_log::{self, ReceiptLogVerification};
use wasm_bindgen::prelude::*;

fn parse_key_set(value: &Value) -> std::result::Result<KeySet, String> {
    if let Some(keys) = value.get("keys") {
        if keys.is_object() || keys.is_array() {
            return KeySet::parse(&json!({"keys": keys})).map_err(|e| e.to_string());
        }
    }
    if value.get("kty").is_some() {
        return KeySet::parse(&json!({"keys": [value]})).map_err(|e| e.to_string());
    }
    KeySet::parse(value).map_err(|e| e.to_string())
}

fn parse_now(value: Option<&Value>) -> Option<jiff::Timestamp> {
    match value? {
        Value::String(text) => jiff::Timestamp::from_str(text).ok(),
        Value::Number(number) => number
            .as_i64()
            .map(jiff::Timestamp::from_millisecond)
            .transpose()
            .ok()
            .flatten(),
        _ => None,
    }
}

fn js_out(value: Value) -> String {
    value.to_string()
}

fn verify_receipt_value(input: Value) -> Value {
    let signed = if input.get("receipt").is_some()
        && input.get("signature").is_some()
        && input.get("keys").is_none()
        && input.get("keySet").is_none()
        && input.get("key_set").is_none()
    {
        input.clone()
    } else {
        input
            .get("receipt")
            .or_else(|| input.get("signed"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let keys_value = input
        .get("keys")
        .or_else(|| input.get("keySet"))
        .or_else(|| input.get("key_set"));
    let Some(keys_value) = keys_value else {
        return json!({"valid": false, "reason": "keys: expected key set"});
    };
    let keys = match parse_key_set(keys_value) {
        Ok(keys) => keys,
        Err(reason) => return json!({"valid": false, "reason": reason}),
    };
    let now = parse_now(input.get("now"));
    let receipt = match parse_signed_receipt_value(&signed) {
        Ok(receipt) => receipt,
        Err(error) => return json!({"valid": false, "reason": error.to_string()}),
    };
    match verify_signed_receipt_at(&receipt, &keys, now.as_ref()) {
        Ok(()) => {
            let mut out = Map::new();
            out.insert("valid".into(), json!(true));
            out.insert(
                "receipt".into(),
                serde_json::to_value(&receipt).unwrap_or(Value::Null),
            );
            Value::Object(out)
        }
        Err(failure) => {
            let mut out = Map::new();
            out.insert("valid".into(), json!(false));
            out.insert("reason".into(), json!(failure.reason));
            out.insert("kind".into(), json!(format!("{:?}", failure.kind)));
            if let Some(key_id) = failure.key_id {
                out.insert("keyId".into(), json!(key_id));
            }
            Value::Object(out)
        }
    }
}

#[wasm_bindgen(js_name = verifyReceipt)]
pub fn verify_receipt(input: &str) -> String {
    let value: Value = match serde_json::from_str(input) {
        Ok(value) => value,
        Err(error) => {
            return js_out(json!({"valid": false, "reason": format!("invalid JSON: {error}")}))
        }
    };
    js_out(verify_receipt_value(value))
}

#[wasm_bindgen(js_name = verifyKeySet)]
pub fn verify_key_set(input: &str) -> String {
    let value: Value = match serde_json::from_str(input) {
        Ok(value) => value,
        Err(error) => {
            return js_out(json!({"valid": false, "reason": format!("invalid JSON: {error}")}))
        }
    };
    if value.get("receipt").is_some() || value.get("signed").is_some() {
        return js_out(verify_receipt_value(value));
    }
    let key_set =
        if value.get("type").and_then(|v| v.as_str()) == Some("tollway-receipt-log-checkpoint") {
            value
                .get("checkpoint")
                .or_else(|| value.get("keys"))
                .unwrap_or(&value)
        } else {
            value
                .get("keySet")
                .or_else(|| value.get("keys"))
                .unwrap_or(&value)
        };
    match parse_key_set(key_set) {
        Ok(_) => js_out(json!({"valid": true})),
        Err(reason) => js_out(json!({"valid": false, "reason": reason})),
    }
}

#[wasm_bindgen(js_name = verifyLog)]
pub fn verify_log(input: &str) -> String {
    let value: Value = match serde_json::from_str(input) {
        Ok(value) => value,
        Err(error) => {
            return js_out(json!({"valid": false, "reason": format!("invalid JSON: {error}")}))
        }
    };
    let entries = match value.get("entries").and_then(Value::as_array) {
        Some(entries) => entries.as_slice(),
        None => return js_out(json!({"valid": false, "reason": "entries: expected array"})),
    };
    let keys = value
        .get("keys")
        .or_else(|| value.get("keySet"))
        .or_else(|| value.get("key_set"))
        .map(parse_key_set);
    let keys = match keys {
        Some(Ok(keys)) => Some(keys),
        Some(Err(reason)) => {
            return js_out(json!({"valid": false, "kind": "invalid-key-set", "reason": reason}))
        }
        None => None,
    };
    let checkpoint = value.get("checkpoint");
    let log_id = value.get("logId").and_then(Value::as_str);
    match receipt_log::verify_receipt_log(entries, keys.as_ref(), checkpoint, log_id) {
        ReceiptLogVerification::Valid { size, head_hash } => {
            js_out(json!({"valid": true, "size": size, "headHash": head_hash}))
        }
        ReceiptLogVerification::Invalid { kind, seq, reason } => {
            let mut out = Map::new();
            out.insert("valid".into(), json!(false));
            out.insert("kind".into(), json!(kind.as_str()));
            out.insert("reason".into(), json!(reason));
            if let Some(seq) = seq {
                out.insert("seq".into(), json!(seq));
            }
            js_out(Value::Object(out))
        }
    }
}
