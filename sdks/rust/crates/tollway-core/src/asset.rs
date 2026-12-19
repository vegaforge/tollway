use crate::TollwayError;

const INVALID_ASSET: &str = "invalid-receipt";

pub fn is_stellar_destination_address(address: &str) -> bool {
    is_valid_stellar_strkey(address, &[b'G', b'C', b'M'])
}

pub fn is_stellar_asset_contract_address(address: &str) -> bool {
    is_valid_stellar_strkey(address, &[b'C'])
}

fn is_valid_stellar_strkey(s: &str, allowed_prefixes: &[u8]) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if !allowed_prefixes.contains(&bytes[0]) {
        return false;
    }
    let valid_len = match bytes[0] {
        b'M' => 69,
        b'G' | b'C' => 56,
        _ => return false,
    };
    if bytes.len() != valid_len {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7'))
    {
        return false;
    }
    let decoded = match decode_base32(s) {
        Some(v) => v,
        None => return false,
    };
    if decoded.len() < 3 {
        return false;
    }
    let (payload, checksum_bytes) = decoded.split_at(decoded.len() - 2);
    let checksum = u16::from_le_bytes([checksum_bytes[0], checksum_bytes[1]]);
    crc16_xmodem(payload) == checksum
}

fn decode_base32(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'2'..=b'7' => (b - b'2') as u32 + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | val;
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Parses and validates an asset identifier.
/// Accepts `native`, a Stellar asset contract address (`C...`), or `CODE:ISSUER`.
pub fn parse_asset(asset: &str) -> Result<String, TollwayError> {
    if asset == "native" {
        return Ok(asset.to_string());
    }
    if let Some((code, issuer)) = asset.split_once(':') {
        if !is_valid_asset_code(code) {
            return Err(TollwayError::new(INVALID_ASSET, "invalid asset code"));
        }
        if !is_stellar_destination_address(issuer) {
            return Err(TollwayError::new(INVALID_ASSET, "invalid asset issuer"));
        }
        return Ok(asset.to_string());
    }
    if is_stellar_asset_contract_address(asset) {
        return Ok(asset.to_string());
    }
    Err(TollwayError::new(INVALID_ASSET, "invalid asset"))
}

fn is_valid_asset_code(code: &str) -> bool {
    let len = code.len();
    (1..=12).contains(&len)
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric())
}
