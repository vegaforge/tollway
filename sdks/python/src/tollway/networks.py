"""Stellar networks and their CAIP-2 ids, matching stellar-caip2.ts.

Tollway names its networks `testnet` and `mainnet`. The x402 and MPP wires use
the CAIP-2 ids `stellar:testnet` and `stellar:pubnet`. `stellar:*` is the
wildcard a facilitator may advertise; it is never a network a payment settles
on, so it is accepted when parsing capabilities but not by `caip2_to_network`.
"""

from __future__ import annotations

import re
from typing import Final, Literal

from .errors import TollwayError

StellarNetwork = Literal["testnet", "mainnet"]

STELLAR_NETWORKS: Final[tuple[StellarNetwork, ...]] = ("testnet", "mainnet")

STELLAR_PUBNET_CAIP2: Final = "stellar:pubnet"
STELLAR_TESTNET_CAIP2: Final = "stellar:testnet"
STELLAR_WILDCARD_CAIP2: Final = "stellar:*"

_CAIP2_BY_NETWORK: Final[dict[StellarNetwork, str]] = {
    "testnet": STELLAR_TESTNET_CAIP2,
    "mainnet": STELLAR_PUBNET_CAIP2,
}
_NETWORK_BY_CAIP2: Final[dict[str, StellarNetwork]] = {
    value: key for key, value in _CAIP2_BY_NETWORK.items()
}
_PASSPHRASE: Final[dict[StellarNetwork, str]] = {
    "testnet": "Test SDF Network ; September 2015",
    "mainnet": "Public Global Stellar Network ; September 2015",
}

# A G-account or C-contract (56 characters) or an M muxed account (69).
_DESTINATION = re.compile(r"(?:[GC][ABCD][A-Z2-7]{54}|M[ABCD][A-Z2-7]{67})")
_ASSET_CONTRACT = re.compile(r"C[ABCD][A-Z2-7]{54}")


def is_stellar_network(value: object) -> bool:
    """True for `testnet` and `mainnet`."""
    return value in _CAIP2_BY_NETWORK


def network_to_caip2(network: StellarNetwork) -> str:
    """The CAIP-2 id for a Tollway network name."""
    try:
        return _CAIP2_BY_NETWORK[network]
    except KeyError:
        raise TollwayError(
            "payment-failed", f"unknown Stellar network {network!r}"
        ) from None


def caip2_to_network(caip2: str) -> StellarNetwork:
    """The Tollway network for a CAIP-2 id; unknown chains and the wildcard fail."""
    try:
        return _NETWORK_BY_CAIP2[caip2]
    except KeyError:
        raise TollwayError(
            "payment-failed", f"unknown CAIP-2 network {caip2!r}"
        ) from None


def network_passphrase(network: StellarNetwork) -> str:
    """The network passphrase that signs transactions for `network`."""
    try:
        return _PASSPHRASE[network]
    except KeyError:
        raise TollwayError(
            "payment-failed", f"unknown Stellar network {network!r}"
        ) from None


def is_stellar_destination_address(address: str) -> bool:
    """True for a G, C or M address by shape, as @x402/stellar checks it."""
    return _DESTINATION.fullmatch(address) is not None


def is_stellar_asset_address(address: str) -> bool:
    """True for a token contract address by shape, as @x402/stellar checks it."""
    return _ASSET_CONTRACT.fullmatch(address) is not None
