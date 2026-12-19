//! RFC 8785 (JSON Canonicalization Scheme) for receipt signatures and offer
//! hashes (#432).
//!
//! Output rules:
//! - object members sorted by UTF-16 code units of their names;
//! - no insignificant whitespace;
//! - strings escaped as `JSON.stringify` does (non-ASCII written as-is);
//! - numbers written with ECMAScript `Number.prototype.toString` rules.
//!
//! Duplicate member names are rejected at parse time by
//! `tollway-test-support`, because a parsed `serde_json::Value` cannot hold them.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// Largest integer every IEEE double holds exactly; above it ECMAScript rounds.
const MAX_SAFE_INTEGER: u64 = (1u64 << 53) - 1;

/// Serialises `value` as RFC 8785 canonical JSON text.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

/// RFC 8785 bytes of `value`, the input to every signature and hash.
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    canonical_json(value).into_bytes()
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(&canonical_number(n)),
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, member)) in sorted_members(map).into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_canonical(member, out);
            }
            out.push('}');
        }
    }
}

/// Members ordered by UTF-16 code units, as RFC 8785 section 3.2.3 requires.
fn sorted_members(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut members: Vec<(&String, &Value)> = map.iter().collect();
    members.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    members
}

/// `JSON.stringify`-compatible string escaping.
fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn canonical_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        if i.unsigned_abs() <= MAX_SAFE_INTEGER {
            return i.to_string();
        }
    }
    if let Some(u) = n.as_u64() {
        if u <= MAX_SAFE_INTEGER {
            return u.to_string();
        }
    }
    // Anything else is an IEEE double on the wire, so format the double.
    ecmascript_number(n.as_f64().unwrap_or(f64::NAN))
}

/// ECMAScript `Number::toString` (ECMA-262 section 6.1.6.1.20) for finite doubles.
/// Rust's `{:e}` yields the shortest round-tripping digits, which is what the
/// ECMAScript algorithm also selects.
pub fn ecmascript_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let sci = format!("{:e}", value.abs());
    let (mantissa, exponent) = sci.split_once('e').expect("{:e} always contains e");
    let exponent: i32 = exponent.parse().expect("{:e} exponent is an integer");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exponent + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let exp_sign = if e < 0 { "-" } else { "+" };
        let mant = if k == 1 {
            digits.clone()
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        format!("{mant}e{exp_sign}{}", e.abs())
    };
    format!("{sign}{body}")
}

/// The offer fields hashed by `hashOffer` (`docs/receipt-format.md`, Receipt v2),
/// in the order the spec lists them. `models` keeps its order.
const OFFER_REQUIRED: [&str; 6] = ["resource", "amount", "asset", "payTo", "network", "models"];
const OFFER_OPTIONAL: [&str; 3] = ["mppSessionSupported", "facilitatorUrl", "quote"];

/// SHA-256 of the RFC 8785 bytes of the offer as the challenge sent it, base64url
/// without padding. Two offers that differ in models order or facilitator hash
/// differently (#432).
pub fn hash_offer(offer: &Value) -> Result<String> {
    let source = offer
        .as_object()
        .ok_or_else(|| Error::CorruptReceipt("offer is not an object".into()))?;
    let mut picked = Map::new();
    for field in OFFER_REQUIRED {
        let value = source
            .get(field)
            .ok_or_else(|| Error::CorruptReceipt(format!("offer has no {field} field")))?;
        picked.insert(field.to_string(), value.clone());
    }
    for field in OFFER_OPTIONAL {
        if let Some(value) = source.get(field) {
            picked.insert(field.to_string(), value.clone());
        }
    }
    let digest = Sha256::digest(canonical_bytes(&Value::Object(picked)));
    Ok(B64.encode(digest))
}

#[cfg(test)]
mod tests {
    use super::canonical_json;
    use serde_json::json;

    #[test]
    fn sorts_object_keys() {
        let value = json!({"b": 1, "a": {"d": 2, "c": 3}});
        assert_eq!(canonical_json(&value), r#"{"a":{"c":3,"d":2},"b":1}"#);
    }
}
