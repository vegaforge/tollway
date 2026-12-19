//! Stellar network identifiers and CAIP-2 mapping (#551).
//!
//! This matches `packages/server/src/stellar-caip2.ts` and the network
//! passphrases that `@x402/stellar` uses.

use crate::TollwayError;

/// Error code for a rejected network, matching the TypeScript `invalid-network`.
pub const INVALID_NETWORK: &str = "invalid-network";

/// The Stellar networks a client settles on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            Self::Testnet => "stellar:testnet",
            Self::Mainnet => "stellar:pubnet",
        }
    }

    /// Parses a CAIP-2 network name. Returns `None` for unknown chains.
    #[must_use]
    pub fn try_from_caip2(caip2: &str) -> Option<Self> {
        match caip2 {
            "stellar:testnet" => Some(Self::Testnet),
            "stellar:pubnet" => Some(Self::Mainnet),
            _ => None,
        }
    }

    /// The Stellar network passphrase for this network.
    #[must_use]
    pub fn passphrase(self) -> &'static str {
        match self {
            Self::Testnet => "Test SDF Network ; September 2015",
            Self::Mainnet => "Public Global Stellar Network ; September 2015",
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

/// Parses a CAIP-2 network name, rejecting unknown chains with `invalid-network`.
pub fn parse_network(caip2: &str) -> Result<Network, TollwayError> {
    Network::try_from_caip2(caip2).ok_or_else(|| {
        TollwayError::new(INVALID_NETWORK, format!("unknown CAIP-2 network: {caip2}"))
    })
}

/// Formats a network as its CAIP-2 name.
#[must_use]
pub fn format_network(network: Network) -> String {
    network.caip2().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_round_trips_through_parse_and_format() {
        for network in [Network::Testnet, Network::Mainnet] {
            let parsed = parse_network(&format_network(network)).expect("network must parse");
            assert_eq!(parsed, network);
        }
    }

    #[test]
    fn maps_the_network_passphrases() {
        assert_eq!(
            Network::Testnet.passphrase(),
            "Test SDF Network ; September 2015"
        );
        assert_eq!(
            Network::Mainnet.passphrase(),
            "Public Global Stellar Network ; September 2015"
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
}
