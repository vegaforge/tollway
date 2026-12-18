"""Tollway SDK for Python.

The public API is fixed by docs/adr/ADR-2026-12-17-python-sdk.md. Receipt
primitives are pure; I/O belongs to the client and server modules added later.
"""

from __future__ import annotations

from .canonical import canonical_bytes, canonical_json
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

__version__ = "0.1.0"

__all__ = [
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
