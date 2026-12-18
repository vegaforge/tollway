"""Stellar strkey decoding with the CRC16 checksum.

A strkey is base32 of `version byte || payload || CRC16-XModem(little endian)`.
Only the two kinds Tollway reads are supported: ed25519 public keys (`G...`)
and contract ids (`C...`).
"""

from __future__ import annotations

import base64
import binascii
import re
from typing import Literal

_VERSION_ACCOUNT = 6 << 3
_VERSION_CONTRACT = 2 << 3
_BASE32 = re.compile(r"[A-Z2-7]{56}")

StrkeyKind = Literal["account", "contract"]


def _crc16_xmodem(data: bytes) -> int:
    crc = 0
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) if crc & 0x8000 else (crc << 1)
            crc &= 0xFFFF
    return crc


def decode_strkey(text: str) -> tuple[StrkeyKind, bytes] | None:
    """Return the kind and 32-byte payload of a valid G or C strkey, else None."""
    if not _BASE32.fullmatch(text):
        return None
    try:
        raw = base64.b32decode(text)
    except (binascii.Error, ValueError):
        return None
    body, checksum = raw[:-2], raw[-2:]
    if int.from_bytes(checksum, "little") != _crc16_xmodem(body):
        return None
    version, payload = body[0], body[1:]
    if len(payload) != 32:
        return None
    if version == _VERSION_ACCOUNT:
        return ("account", payload)
    if version == _VERSION_CONTRACT:
        return ("contract", payload)
    return None


def encode_strkey(kind: StrkeyKind, payload: bytes) -> str:
    """Encode a 32-byte payload as a G or C strkey."""
    if len(payload) != 32:
        raise ValueError("a strkey payload is 32 bytes")
    body = (
        bytes([_VERSION_ACCOUNT if kind == "account" else _VERSION_CONTRACT]) + payload
    )
    checksum = _crc16_xmodem(body).to_bytes(2, "little")
    return base64.b32encode(body + checksum).decode("ascii")
