//! Stellar asset identifiers (#551).
//!
//! An offer asset is `native` for XLM, a Soroban token contract address
//! (`C...`), or a classic asset as `CODE:ISSUER`. The classic asset issuer is
//! checked with the Stellar strkey checksum, matching the TypeScript and Go
//! SDKs.

use crate::TollwayError;

/// Error code for a rejected asset, matching the TypeScript `invalid-receipt`.
pub const INVALID_ASSET: &str = "invalid-receipt";

/// The token asset an offer is priced in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asset {
    /// The native XLM asset.
    Native,
    /// A Soroban token contract address (`C...`).
    Contract(String),
    /// A classic asset, `CODE:ISSUER`.
    Classic {
        /// Asset code, 1-12 ASCII letters or digits.
        code: String,
        /// Issuer Stellar account address (`G...`), with a valid strkey checksum.
        issuer: String,
    },
}

impl Asset {
    /// Parses a Stellar asset identifier.
    ///
    /// Accepts `native`, a contract address (`C...`), or `CODE:ISSUER` with a
    /// valid `G...` issuer. Everything else is rejected with `invalid-receipt`.
    pub fn parse(value: &str) -> Result<Self, TollwayError> {
        if value == "native" {
            return Ok(Self::Native);
        }
        if is_contract_address(value) {
            return Ok(Self::Contract(value.to_string()));
        }
        if let Some((code, issuer)) = value.split_once(':') {
            if is_asset_code(code) && is_stellar_account(issuer) {
                return Ok(Self::Classic {
                    code: code.to_string(),
                    issuer: issuer.to_string(),
                });
            }
        }
        Err(TollwayError::new(
            INVALID_ASSET,
            format!("asset {value:?} is not a contract address, CODE:ISSUER or native"),
        ))
    }

    /// Formats the asset back to its canonical wire string.
    #[must_use]
    pub fn to_wire(&self) -> String {
        match self {
            Self::Native => "native".to_string(),
            Self::Contract(address) => address.clone(),
            Self::Classic { code, issuer } => format!("{code}:{issuer}"),
        }
    }
}

/// True for a Soroban contract address (`C` plus 55 base32 characters).
fn is_contract_address(value: &str) -> bool {
    value.len() == 56 && value.starts_with('C') && value.bytes().skip(1).all(is_base32_char)
}

/// True for a classic asset code: 1-12 ASCII letters or digits.
fn is_asset_code(code: &str) -> bool {
    (1..=12).contains(&code.len()) && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// True for a Stellar `G...` account address with a valid strkey checksum.
fn is_stellar_account(value: &str) -> bool {
    if value.len() != 56 || !value.starts_with('G') {
        return false;
    }
    if !value.bytes().all(is_base32_char) {
        return false;
    }
    let Some(decoded) = base32_decode(value) else {
        return false;
    };
    if decoded.len() != 35 || decoded[0] != 48 {
        return false;
    }
    let checksum = u16::from(decoded[33]) | (u16::from(decoded[34]) << 8);
    crc16_xmodem(&decoded[..33]) == checksum
}

fn is_base32_char(byte: u8) -> bool {
    byte.is_ascii_uppercase() || (b'2'..=b'7').contains(&byte)
}

fn base32_decode(value: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = Vec::with_capacity(value.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in value.bytes() {
        let index = ALPHABET.iter().position(|&c| c == byte)?;
        buffer = (buffer << 5) | index as u32;
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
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

#[cfg(test)]
mod tests {
    use super::*;

    const USDC_ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const CONTRACT: &str = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";

    #[test]
    fn asset_round_trips_through_parse_and_format() {
        for value in [
            "native".to_string(),
            CONTRACT.to_string(),
            format!("USDC:{USDC_ISSUER}"),
        ] {
            let asset = Asset::parse(&value).expect("asset must parse");
            assert_eq!(asset.to_wire(), value);
        }
    }

    #[test]
    fn parses_the_three_asset_forms() {
        assert_eq!(
            Asset::parse("native").expect("native asset must parse"),
            Asset::Native
        );
        assert_eq!(
            Asset::parse(CONTRACT).expect("contract asset must parse"),
            Asset::Contract(CONTRACT.to_string())
        );
        assert_eq!(
            Asset::parse(&format!("USDC:{USDC_ISSUER}")).expect("classic asset must parse"),
            Asset::Classic {
                code: "USDC".to_string(),
                issuer: USDC_ISSUER.to_string(),
            }
        );
    }

    #[test]
    fn rejects_invalid_assets() {
        for value in [
            "",
            "NOPE",
            "XLM",
            "USDC:not-an-issuer",
            &format!("USDC:{}Y", &USDC_ISSUER[..55]),
            &format!("{}:{}", "A".repeat(13), USDC_ISSUER),
            &format!("USDC:{}", "G".repeat(56)),
            &format!("USDC:{}", &USDC_ISSUER[..55]),
        ] {
            let error = Asset::parse(value).expect_err("asset must be rejected");
            assert_eq!(error.code(), INVALID_ASSET);
        }
    }
}
