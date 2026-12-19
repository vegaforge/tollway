//! Strict base64 and base64url helpers (#551).
//!
//! Standard base64 requires the standard alphabet and padding. The base64url
//! helpers match `packages/core/src/encoding.ts`: URL-safe alphabet, no padding
//! on output, and the standard alphabet rejected on input.

use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;

/// A value could not be decoded with the strict alphabet and padding rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodingError;

impl std::fmt::Display for EncodingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid base64 encoding")
    }
}

impl std::error::Error for EncodingError {}

/// Encodes bytes as standard base64 with padding.
#[must_use]
pub fn bytes_to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// Decodes standard base64 with padding. Rejects the URL-safe alphabet.
pub fn base64_to_bytes(value: &str) -> Result<Vec<u8>, EncodingError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.contains('-') || value.contains('_') {
        return Err(EncodingError);
    }
    STANDARD.decode(value).map_err(|_| EncodingError)
}

/// Encodes bytes as unpadded URL-safe base64.
#[must_use]
pub fn bytes_to_base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes URL-safe base64. Rejects the standard alphabet.
///
/// Accepts unpadded input (the canonical form) and padded input.
pub fn base64url_to_bytes(value: &str) -> Result<Vec<u8>, EncodingError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.contains('+') || value.contains('/') {
        return Err(EncodingError);
    }
    URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| URL_SAFE.decode(value))
        .map_err(|_| EncodingError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_base64_is_strict() {
        let raw = b"hello";
        let encoded = bytes_to_base64(raw);
        assert_eq!(encoded, "aGVsbG8=");
        assert_eq!(base64_to_bytes(&encoded).expect("decode"), raw);
        assert!(base64_to_bytes("aGVsbG8-").is_err());
        assert!(base64_to_bytes("aGVsbG8").is_err());
    }

    #[test]
    fn base64url_matches_typescript() {
        let raw = b"hello";
        assert_eq!(bytes_to_base64url(raw), "aGVsbG8");
        assert_eq!(base64url_to_bytes("aGVsbG8").expect("decode"), raw);
        assert!(base64url_to_bytes("aGVsbG8+").is_err());
        assert_eq!(bytes_to_base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
        assert_eq!(
            base64url_to_bytes("-_-_").expect("decode"),
            vec![0xfb, 0xff, 0xbf]
        );
    }
}
