//! Stellar network identifiers and CAIP-2 mapping (#551).
//!
//! This matches `packages/server/src/stellar-caip2.ts` and the network
//! passphrases that `@x402/stellar` uses.

use serde::{Deserialize, Serialize};

use crate::TollwayError;

/// Error code for a rejected network, matching the TypeScript
/// `offer-network-mismatch`.
pub const INVALID_NETWORK: &str = "offer-network-mismatch";

/// CAIP-2 identifier for Stellar mainnet.
pub const STELLAR_PUBNET_CAIP2: &str = "stellar:pubnet";
/// CAIP-2 identifier for Stellar testnet.
pub const STELLAR_TESTNET_CAIP2: &str = "stellar:testnet";
/// Wildcard Stellar CAIP-2 identifier used in discovery documents.
pub const STELLAR_WILDCARD_CAIP2: &str = "stellar:*";

/// Stellar testnet network passphrase.
pub const STELLAR_TESTNET_PASSPHRASE: &str = "Test SDF Network ; September 2015";
/// Stellar mainnet network passphrase.
pub const STELLAR_MAINNET_PASSPHRASE: &str = "Public Global Stellar Network ; September 2015";

/// The Stellar networks a client settles on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    /// Stellar testnet.
    Testnet,
    /// Stellar mainnet (public).
    Mainnet,
}

impl Network {
    /// The CAIP-2 name for this network, for example `stellar:testnet`.
    #[must_use]
    pub fn caip2(self) -> &'static str {
        match self {
            Self::Testnet => STELLAR_TESTNET_CAIP2,
            Self::Mainnet => STELLAR_PUBNET_CAIP2,
        }
    }

    /// Parses a CAIP-2 network name. Returns `None` for unknown chains.
    #[must_use]
    pub fn try_from_caip2(caip2: &str) -> Option<Self> {
        match caip2 {
            STELLAR_TESTNET_CAIP2 => Some(Self::Testnet),
            STELLAR_PUBNET_CAIP2 => Some(Self::Mainnet),
            _ => None,
        }
    }

    /// The Stellar network passphrase for this network.
    #[must_use]
    pub fn passphrase(self) -> &'static str {
        match self {
            Self::Testnet => STELLAR_TESTNET_PASSPHRASE,
            Self::Mainnet => STELLAR_MAINNET_PASSPHRASE,
        }
    }

    /// Whether this network is the testnet.
    #[must_use]
    pub fn is_testnet(self) -> bool {
        matches!(self, Self::Testnet)
    }

    /// Whether this network is the mainnet.
    #[must_use]
    pub fn is_mainnet(self) -> bool {
        matches!(self, Self::Mainnet)
    }
}

/// Formats a network as its CAIP-2 name.
#[must_use]
pub fn network_to_caip2(network: Network) -> &'static str {
    network.caip2()
}

/// Parses a CAIP-2 network name, rejecting unknown chains.
pub fn parse_network(caip2: &str) -> Result<Network, TollwayError> {
    Network::try_from_caip2(caip2).ok_or_else(|| {
        TollwayError::new(INVALID_NETWORK, format!("unknown CAIP-2 network: {caip2}"))
    })
}

/// Parses a CAIP-2 network name, rejecting unknown chains.
pub fn caip2_to_network(caip2: &str) -> Result<Network, TollwayError> {
    parse_network(caip2)
}

/// Formats a network as its CAIP-2 name.
#[must_use]
pub fn format_network(network: Network) -> String {
    network.caip2().to_string()
}

/// The Stellar network passphrase for a network.
#[must_use]
pub fn network_passphrase(network: Network) -> &'static str {
    network.passphrase()
}

/// The Stellar network passphrase for a CAIP-2 network name.
pub fn passphrase_for_caip2(caip2: &str) -> Result<&'static str, TollwayError> {
    Ok(parse_network(caip2)?.passphrase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_round_trips_through_parse_and_format() {
        for network in [Network::Testnet, Network::Mainnet] {
            let parsed = parse_network(&format_network(network)).expect("network must parse");
            assert_eq!(parsed, network);
            assert_eq!(caip2_to_network(network_to_caip2(network)), Ok(network));
        }
    }

    #[test]
    fn maps_the_network_passphrases() {
        assert_eq!(
            network_passphrase(Network::Testnet),
            "Test SDF Network ; September 2015"
        );
        assert_eq!(
            passphrase_for_caip2("stellar:pubnet"),
            Ok("Public Global Stellar Network ; September 2015")
        );
    }

    #[test]
    fn rejects_unknown_chains() {
        for value in [
            "",
            "stellar:futurenet",
            "ethereum:1",
            "stellar:pubnet:extra",
        ] {
            let error = parse_network(value).expect_err("network must be rejected");
            assert_eq!(error.code(), INVALID_NETWORK);
        }
    }

    #[test]
    fn serializes_network_as_lowercase_wire_name() {
        assert_eq!(
            serde_json::to_string(&Network::Testnet).expect("serialize network"),
            "\"testnet\""
        );
        let parsed: Network = serde_json::from_str("\"mainnet\"").expect("deserialize network");
        assert_eq!(parsed, Network::Mainnet);
    }
}
