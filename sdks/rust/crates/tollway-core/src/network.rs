use crate::types::StellarNetwork;
use crate::{TollwayError};

pub const STELLAR_PUBNET_CAIP2: &str = "stellar:pubnet";
pub const STELLAR_TESTNET_CAIP2: &str = "stellar:testnet";
pub const STELLAR_WILDCARD_CAIP2: &str = "stellar:*";

pub const STELLAR_TESTNET_PASSPHRASE: &str = "Test SDF Network ; September 2015";
pub const STELLAR_MAINNET_PASSPHRASE: &str = "Public Global Stellar Network ; September 2015";

pub fn network_to_caip2(network: StellarNetwork) -> &'static str {
    match network {
        StellarNetwork::Testnet => STELLAR_TESTNET_CAIP2,
        StellarNetwork::Mainnet => STELLAR_PUBNET_CAIP2,
    }
}

pub fn caip2_to_network(caip2: &str) -> Result<StellarNetwork, TollwayError> {
    match caip2 {
        STELLAR_TESTNET_CAIP2 => Ok(StellarNetwork::Testnet),
        STELLAR_PUBNET_CAIP2 => Ok(StellarNetwork::Mainnet),
        _ => Err(TollwayError::new(
            "offer-network-mismatch",
            format!("unknown Stellar CAIP-2 network: {caip2}"),
        )),
    }
}

pub fn network_passphrase(network: StellarNetwork) -> &'static str {
    match network {
        StellarNetwork::Testnet => STELLAR_TESTNET_PASSPHRASE,
        StellarNetwork::Mainnet => STELLAR_MAINNET_PASSPHRASE,
    }
}

pub fn passphrase_for_caip2(caip2: &str) -> Result<&'static str, TollwayError> {
    let network = caip2_to_network(caip2)?;
    Ok(network_passphrase(network))
}
