"""Tollway SDK for Python.

The public API is fixed by docs/adr/ADR-2026-12-17-python-sdk.md. Receipt
primitives are pure; I/O belongs to the client and server modules added later.
"""

from __future__ import annotations

from .amounts import format_amount, is_amount, parse_amount
from .assets import Asset, parse_asset
from .canonical import canonical_bytes, canonical_json
from .challenge import offer_from_challenge
from .encoding import (
    base64_to_bytes,
    base64url_to_bytes,
    bytes_to_base64,
    bytes_to_base64url,
    utf8_bytes,
)
from .errors import TollwayError, TollwayErrorCode
from .headers import (
    MPP_AUTHORIZATION_HEADER,
    PAYMENT_REQUIRED_HEADER,
    PAYMENT_RESPONSE_HEADER,
    PAYMENT_SIGNATURE_HEADER,
    TOLLWAY_CHANNEL_HEADER,
    TOLLWAY_QUOTE_HEADER,
    TOLLWAY_RECEIPT_HEADER,
    decode_header,
    decode_payment_required_header,
    decode_payment_response_header,
    decode_payment_signature_header,
    decode_x402_header,
    encode_header,
    encode_payment_required_header,
    encode_payment_response_header,
    encode_payment_signature_header,
    encode_x402_header,
    hash_offer,
    read_header,
    read_mpp_credential,
)
from .networks import (
    STELLAR_NETWORKS,
    STELLAR_PUBNET_CAIP2,
    STELLAR_TESTNET_CAIP2,
    STELLAR_WILDCARD_CAIP2,
    StellarNetwork,
    caip2_to_network,
    is_stellar_asset_address,
    is_stellar_destination_address,
    network_passphrase,
    network_to_caip2,
)
from .offer_checks import (
    OfferChecks,
    OfferNetworkMismatchError,
    OfferRejectedError,
    run_offer_checks,
    validate_offer_checks,
)
from .options import ChannelThreshold, RouteDecision, Traffic, select_model
from .quote import Quote, parse_quote, read_quote
from .receipt_store import (
    MemoryReceiptStore,
    ReceiptFilter,
    ReceiptPage,
    ReceiptStore,
    SpendEvent,
    SpendLedgerTotals,
    SpendTotal,
    SqliteReceiptStore,
    spent_since,
)
from .receipts import validate_signed_receipt
from .types import SETTLEMENT_MODELS, PaymentOffer, SettlementModel

__version__ = "0.1.0"

__all__ = [
    "MemoryReceiptStore",
    "ReceiptFilter",
    "ReceiptPage",
    "ReceiptStore",
    "SpendEvent",
    "SpendLedgerTotals",
    "SpendTotal",
    "SqliteReceiptStore",
    "spent_since",
    "validate_signed_receipt",
    "ChannelThreshold",
    "OfferChecks",
    "OfferNetworkMismatchError",
    "OfferRejectedError",
    "Quote",
    "RouteDecision",
    "Traffic",
    "offer_from_challenge",
    "parse_quote",
    "read_quote",
    "run_offer_checks",
    "select_model",
    "validate_offer_checks",
    "Asset",
    "PaymentOffer",
    "SettlementModel",
    "StellarNetwork",
    "SETTLEMENT_MODELS",
    "STELLAR_NETWORKS",
    "STELLAR_PUBNET_CAIP2",
    "STELLAR_TESTNET_CAIP2",
    "STELLAR_WILDCARD_CAIP2",
    "base64_to_bytes",
    "base64url_to_bytes",
    "bytes_to_base64",
    "bytes_to_base64url",
    "caip2_to_network",
    "format_amount",
    "is_amount",
    "is_stellar_asset_address",
    "is_stellar_destination_address",
    "network_passphrase",
    "network_to_caip2",
    "parse_amount",
    "parse_asset",
    "utf8_bytes",
    "MPP_AUTHORIZATION_HEADER",
    "PAYMENT_REQUIRED_HEADER",
    "PAYMENT_RESPONSE_HEADER",
    "PAYMENT_SIGNATURE_HEADER",
    "TOLLWAY_CHANNEL_HEADER",
    "TOLLWAY_QUOTE_HEADER",
    "TOLLWAY_RECEIPT_HEADER",
    "TollwayError",
    "TollwayErrorCode",
    "__version__",
    "canonical_bytes",
    "canonical_json",
    "decode_header",
    "decode_payment_required_header",
    "decode_payment_response_header",
    "decode_payment_signature_header",
    "decode_x402_header",
    "encode_header",
    "encode_payment_required_header",
    "encode_payment_response_header",
    "encode_payment_signature_header",
    "encode_x402_header",
    "hash_offer",
    "read_header",
    "read_mpp_credential",
]
