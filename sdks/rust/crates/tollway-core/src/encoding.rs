use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodingError;

impl std::fmt::Display for EncodingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid base64 encoding")
    }
}

impl std::error::Error for EncodingError {}

pub fn bytes_to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn base64_to_bytes(value: &str) -> Result<Vec<u8>, EncodingError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.contains('-') || value.contains('_') {
        return Err(EncodingError);
    }
    // strict padding/alpha via STANDARD
    STANDARD.decode(value).map_err(|_| EncodingError)
}

pub fn bytes_to_base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn base64url_to_bytes(value: &str) -> Result<Vec<u8>, EncodingError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.contains('+') || value.contains('/') {
        return Err(EncodingError);
    }
    // accept unpadded (canonical) and also padded base64url
    URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(value))
        .map_err(|_| EncodingError)
}
