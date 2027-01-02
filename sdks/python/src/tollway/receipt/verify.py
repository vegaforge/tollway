"""Build, sign, and strictly verify Tollway receipts (v1 and v2).

Ports packages/core/src/receipt/{receipt,signer,ecdsa,key-set,algorithms}.ts.
Supports Ed25519 (also spelled EdDSA in JOSE key sets), ECDSA P-256 (ES256,
IEEE P1363 low-S), and static key-set documents with active/retired/revoked
key statuses.
"""

from __future__ import annotations

import json
import re
import uuid
from collections.abc import Mapping
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import Any, Literal, Protocol

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, ed25519
from cryptography.hazmat.primitives.asymmetric.utils import (
    decode_dss_signature,
    encode_dss_signature,
)
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

from ..canonical import canonical_bytes
from ..encoding import base64url_to_bytes, bytes_to_base64url
from ..errors import TollwayError
from ..receipts import validate_signed_receipt

ED25519_ALGORITHM = "Ed25519"
EDDSA_ALGORITHM = "EdDSA"
ES256_ALGORITHM = "ES256"
RECEIPT_ALGORITHMS = (ED25519_ALGORITHM, EDDSA_ALGORITHM, ES256_ALGORITHM)

ED25519_PUBLIC_KEY_BYTES = 32
P256_SCALAR_BYTES = 32
P256_SIGNATURE_BYTES = 64
P256_N = int(
    "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
    16,
)
P256_HALF_N = P256_N >> 1


def canonical_algorithm(name: str) -> str:
    """Fold ``Ed25519`` and ``EdDSA`` into one canonical algorithm name."""
    return EDDSA_ALGORITHM if name == ED25519_ALGORITHM else name


def is_receipt_algorithm(name: str) -> bool:
    """Return True when ``name`` is a supported Tollway receipt algorithm."""
    return name in RECEIPT_ALGORITHMS


def normalise_low_s(signature: bytes) -> bytes:
    """Normalise an IEEE P1363 P-256 signature so ``s <= n / 2``."""
    if len(signature) != P256_SIGNATURE_BYTES:
        raise TollwayError(
            "invalid-signature-encoding",
            f"P1363 ECDSA P-256 signature must be {P256_SIGNATURE_BYTES} bytes, "
            f"got {len(signature)}",
        )
    s = int.from_bytes(signature[P256_SCALAR_BYTES:], "big")
    if s <= P256_HALF_N:
        return signature
    return signature[:P256_SCALAR_BYTES] + (P256_N - s).to_bytes(
        P256_SCALAR_BYTES, "big"
    )


def _is_high_s(signature: bytes) -> bool:
    return int.from_bytes(signature[P256_SCALAR_BYTES:], "big") > P256_HALF_N


def _parse_iso_ms(text: str) -> int | None:
    try:
        dt = datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        return None
    if dt.tzinfo is None:
        return None
    return int(round(dt.timestamp() * 1000))


def _iso_now() -> str:
    now = datetime.now(UTC)
    return now.strftime("%Y-%m-%dT%H:%M:%S.") + f"{now.microsecond // 1000:03d}Z"


@dataclass(frozen=True)
class SignatureInput:
    """Payload passed to a receipt verifier."""

    message: bytes
    signature: bytes
    key_id: str
    algorithm: str


@dataclass(frozen=True)
class SignatureCheck:
    """Outcome of checking a receipt signature."""

    valid: bool
    reason: str | None = None


@dataclass(frozen=True)
class ReceiptVerification:
    """Result of ``verify_receipt``: valid with parsed receipt, or invalid."""

    valid: bool
    receipt: dict[str, Any] | None = None
    reason: str | None = None


class ReceiptSigner(Protocol):
    """Signs canonical receipt bytes."""

    @property
    def key_id(self) -> str: ...

    @property
    def algorithm(self) -> str: ...

    def sign(self, message: bytes) -> bytes: ...


class ReceiptVerifier(Protocol):
    """Verifies receipt signatures against trusted keys."""

    def verify(self, sig_input: SignatureInput) -> bool: ...


class DetailedReceiptVerifier(ReceiptVerifier, Protocol):
    """Verifier that also reports a specific failure reason."""

    def check(self, sig_input: SignatureInput) -> SignatureCheck: ...


class Ed25519Signer:
    """Ed25519 receipt signer backed by ``cryptography``."""

    algorithm: str = ED25519_ALGORITHM

    def __init__(
        self, private_key: ed25519.Ed25519PrivateKey, key_id: str | None = None
    ) -> None:
        self._private_key = private_key
        self.public_key: bytes = private_key.public_key().public_bytes(
            Encoding.Raw, PublicFormat.Raw
        )
        self.key_id: str = key_id or bytes_to_base64url(self.public_key)

    @classmethod
    def generate(cls, key_id: str | None = None) -> Ed25519Signer:
        """Generate a fresh Ed25519 keypair."""
        return cls(ed25519.Ed25519PrivateKey.generate(), key_id=key_id)

    @classmethod
    def from_seed(cls, seed: bytes | str, key_id: str | None = None) -> Ed25519Signer:
        """Load an Ed25519 signer from a raw 32-byte or base64url seed."""
        raw = base64url_to_bytes(seed) if isinstance(seed, str) else seed
        if len(raw) != 32:
            raise TollwayError(
                "invalid-signing-key",
                f"Ed25519 seed must be 32 bytes, got {len(raw)}",
            )
        return cls(ed25519.Ed25519PrivateKey.from_private_bytes(raw), key_id=key_id)

    def public_jwk(self) -> dict[str, str]:
        """Export the public half as an RFC 8037 JWK."""
        return {
            "kty": "OKP",
            "crv": ED25519_ALGORITHM,
            "x": bytes_to_base64url(self.public_key),
            "kid": self.key_id,
            "alg": EDDSA_ALGORITHM,
            "use": "sig",
        }

    def sign(self, message: bytes) -> bytes:
        """Sign canonical bytes with Ed25519."""
        return self._private_key.sign(message)


class Ed25519Verifier:
    """Verify Ed25519/EdDSA signatures against trusted public keys by keyId."""

    def __init__(self, public_keys: Mapping[str, bytes | str]) -> None:
        self._keys: dict[str, ed25519.Ed25519PublicKey] = {}
        for key_id, raw in public_keys.items():
            if not isinstance(key_id, str) or not key_id:
                raise TollwayError(
                    "invalid-signing-key",
                    "trusted Ed25519 keyId must be a non-empty string",
                )
            if isinstance(raw, str):
                try:
                    raw_bytes = base64url_to_bytes(raw)
                except TollwayError as exc:
                    raise TollwayError(
                        "invalid-signing-key",
                        f"trusted Ed25519 key {key_id!r} must be unpadded base64url",
                        exc,
                    ) from exc
            elif isinstance(raw, (bytes, bytearray)):
                raw_bytes = bytes(raw)
            else:
                raise TollwayError(
                    "invalid-signing-key",
                    f"trusted Ed25519 key {key_id!r} must be bytes or base64url",
                )
            if len(raw_bytes) != ED25519_PUBLIC_KEY_BYTES:
                raise TollwayError(
                    "invalid-signing-key",
                    f"trusted Ed25519 key {key_id!r} must be "
                    f"{ED25519_PUBLIC_KEY_BYTES} bytes, got {len(raw_bytes)}",
                )
            try:
                self._keys[key_id] = ed25519.Ed25519PublicKey.from_public_bytes(
                    raw_bytes
                )
            except ValueError as exc:
                raise TollwayError(
                    "invalid-signing-key",
                    f"trusted Ed25519 key {key_id!r} is not a valid public key",
                    exc,
                ) from exc

    @classmethod
    def for_signer(cls, signer: Ed25519Signer) -> Ed25519Verifier:
        """Build a verifier trusting ``signer``'s public key."""
        return cls({signer.key_id: signer.public_key})

    def verify(self, sig_input: SignatureInput) -> bool:
        """Return True when the signature matches the trusted Ed25519 key."""
        if canonical_algorithm(sig_input.algorithm) != EDDSA_ALGORITHM:
            return False
        pub = self._keys.get(sig_input.key_id)
        if pub is None or len(sig_input.signature) != 64:
            return False
        try:
            pub.verify(sig_input.signature, sig_input.message)
            return True
        except (InvalidSignature, ValueError):
            return False


class EcdsaP256Signer:
    """ECDSA P-256 (ES256) receipt signer emitting IEEE P1363 low-S signatures."""

    algorithm: str = ES256_ALGORITHM

    def __init__(
        self, private_key: ec.EllipticCurvePrivateKey, key_id: str | None = None
    ) -> None:
        self._private_key = private_key
        nums = private_key.public_key().public_numbers()
        x_bytes = nums.x.to_bytes(P256_SCALAR_BYTES, "big")
        y_bytes = nums.y.to_bytes(P256_SCALAR_BYTES, "big")
        self.public_jwk_coords: dict[str, str] = {
            "x": bytes_to_base64url(x_bytes),
            "y": bytes_to_base64url(y_bytes),
        }
        self.key_id: str = key_id or bytes_to_base64url(b"\x04" + x_bytes + y_bytes)

    @classmethod
    def generate(cls, key_id: str | None = None) -> EcdsaP256Signer:
        """Generate a fresh P-256 keypair."""
        return cls(ec.generate_private_key(ec.SECP256R1()), key_id=key_id)

    def public_jwk(self) -> dict[str, str]:
        """Export the public half as an RFC 7517 P-256 JWK."""
        return {
            "kty": "EC",
            "crv": "P-256",
            "x": self.public_jwk_coords["x"],
            "y": self.public_jwk_coords["y"],
            "kid": self.key_id,
            "alg": ES256_ALGORITHM,
            "use": "sig",
        }

    def sign(self, message: bytes) -> bytes:
        """Sign canonical bytes and return 64-byte IEEE P1363 low-S encoding."""
        der = self._private_key.sign(message, ec.ECDSA(hashes.SHA256()))
        r, s = decode_dss_signature(der)
        raw = r.to_bytes(P256_SCALAR_BYTES, "big") + s.to_bytes(
            P256_SCALAR_BYTES, "big"
        )
        return normalise_low_s(raw)


_KEY_SET_DOC_FIELDS = frozenset({"keys", "issuedAt", "expiresAt"})
_OKP_ENTRY_FIELDS = frozenset({"kty", "crv", "x", "kid", "alg", "use", "status"})
_EC_ENTRY_FIELDS = frozenset({"kty", "crv", "x", "y", "kid", "alg", "use", "status"})
_ACTIVE_STATUS_FIELDS = frozenset({"state"})
_RETIRED_STATUS_FIELDS = frozenset({"state", "retiredAt"})
_REVOKED_STATUS_FIELDS = frozenset({"state", "revokedAt"})
_ISO_DATETIME = re.compile(
    r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})"
)


def _parse_strict_iso_ms(value: Any, path: str) -> int:
    if not isinstance(value, str) or not _ISO_DATETIME.fullmatch(value):
        raise TollwayError(
            "invalid-key-set", f"{path}: expected ISO 8601 datetime string"
        )
    ms = _parse_iso_ms(value)
    if ms is None:
        raise TollwayError(
            "invalid-key-set", f"{path}: expected ISO 8601 datetime string"
        )
    return ms


def _decode_fixed_b64url(value: Any, expected_len: int, path: str) -> bytes:
    if not isinstance(value, str) or not value:
        raise TollwayError(
            "invalid-key-set", f"{path}: expected base64url without padding"
        )
    try:
        raw = base64url_to_bytes(value)
    except TollwayError as exc:
        raise TollwayError(
            "invalid-key-set", f"{path}: expected base64url without padding", exc
        ) from exc
    if len(raw) != expected_len:
        raise TollwayError(
            "invalid-key-set", f"{path}: expected {expected_len} bytes, got {len(raw)}"
        )
    return raw


@dataclass(frozen=True)
class _KeyStatus:
    state: Literal["active", "retired", "revoked"]
    retired_at: str | None = None
    retired_ms: int | None = None


@dataclass(frozen=True)
class _ValidatedKeyEntry:
    kid: str
    kty: Literal["OKP", "EC"]
    alg: str
    status: _KeyStatus
    public_key: ed25519.Ed25519PublicKey | ec.EllipticCurvePublicKey


def _parse_key_status(raw_status: Any, path: str) -> _KeyStatus:
    if not isinstance(raw_status, Mapping):
        raise TollwayError("invalid-key-set", f"{path}: status must be an object")
    state = raw_status.get("state")
    if state == "active":
        unknown = set(raw_status.keys()) - _ACTIVE_STATUS_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: unexpected field(s) {', '.join(sorted(map(str, unknown)))}",
            )
        return _KeyStatus(state="active")
    if state == "retired":
        unknown = set(raw_status.keys()) - _RETIRED_STATUS_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: unexpected field(s) {', '.join(sorted(map(str, unknown)))}",
            )
        retired_at = raw_status.get("retiredAt")
        retired_ms = _parse_strict_iso_ms(retired_at, f"{path}.retiredAt")
        return _KeyStatus(
            state="retired", retired_at=str(retired_at), retired_ms=retired_ms
        )
    if state == "revoked":
        unknown = set(raw_status.keys()) - _REVOKED_STATUS_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: unexpected field(s) {', '.join(sorted(map(str, unknown)))}",
            )
        if "revokedAt" in raw_status:
            _parse_strict_iso_ms(raw_status["revokedAt"], f"{path}.revokedAt")
        return _KeyStatus(state="revoked")
    raise TollwayError(
        "invalid-key-set",
        f"{path}.state: unsupported key status state {state!r}",
    )


def _parse_key_entry(entry: Any, index: int) -> _ValidatedKeyEntry:
    path = f"keys.{index}"
    if not isinstance(entry, Mapping):
        raise TollwayError("invalid-key-set", f"{path}: entry must be an object")
    kid = entry.get("kid")
    if not isinstance(kid, str) or not kid:
        raise TollwayError("invalid-key-set", f"{path}.kid: expected non-empty string")
    if "use" in entry and entry["use"] != "sig":
        raise TollwayError("invalid-key-set", f"{path}.use: expected 'sig'")
    status = (
        _parse_key_status(entry["status"], f"{path}.status")
        if "status" in entry
        else _KeyStatus(state="active")
    )
    kty = entry.get("kty")
    if kty == "OKP":
        unknown = set(entry.keys()) - _OKP_ENTRY_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: unexpected field(s) {', '.join(sorted(map(str, unknown)))}",
            )
        if entry.get("crv") != ED25519_ALGORITHM:
            raise TollwayError(
                "invalid-key-set", f"{path}.crv: expected {ED25519_ALGORITHM!r}"
            )
        if entry.get("alg") != EDDSA_ALGORITHM:
            raise TollwayError(
                "invalid-key-set", f"{path}.alg: expected {EDDSA_ALGORITHM!r}"
            )
        x_bytes = _decode_fixed_b64url(
            entry.get("x"), ED25519_PUBLIC_KEY_BYTES, f"{path}.x"
        )
        try:
            pub: ed25519.Ed25519PublicKey | ec.EllipticCurvePublicKey = (
                ed25519.Ed25519PublicKey.from_public_bytes(x_bytes)
            )
        except ValueError as exc:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: key {kid} could not be imported",
                exc,
            ) from exc
        return _ValidatedKeyEntry(
            kid=kid,
            kty="OKP",
            alg=EDDSA_ALGORITHM,
            status=status,
            public_key=pub,
        )
    if kty == "EC":
        unknown = set(entry.keys()) - _EC_ENTRY_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: unexpected field(s) {', '.join(sorted(map(str, unknown)))}",
            )
        if entry.get("crv") != "P-256":
            raise TollwayError("invalid-key-set", f"{path}.crv: expected 'P-256'")
        if entry.get("alg") != ES256_ALGORITHM:
            raise TollwayError(
                "invalid-key-set", f"{path}.alg: expected {ES256_ALGORITHM!r}"
            )
        x_bytes = _decode_fixed_b64url(entry.get("x"), P256_SCALAR_BYTES, f"{path}.x")
        y_bytes = _decode_fixed_b64url(entry.get("y"), P256_SCALAR_BYTES, f"{path}.y")
        try:
            pub = ec.EllipticCurvePublicNumbers(
                int.from_bytes(x_bytes, "big"),
                int.from_bytes(y_bytes, "big"),
                ec.SECP256R1(),
            ).public_key()
        except ValueError as exc:
            raise TollwayError(
                "invalid-key-set",
                f"{path}: key {kid} could not be imported",
                exc,
            ) from exc
        return _ValidatedKeyEntry(
            kid=kid,
            kty="EC",
            alg=ES256_ALGORITHM,
            status=status,
            public_key=pub,
        )
    raise TollwayError("invalid-key-set", f"{path}.kty: unsupported key type {kty!r}")


def _verify_es256_public_key(
    pub: ec.EllipticCurvePublicKey, signature: bytes, message: bytes
) -> bool:
    if len(signature) != P256_SIGNATURE_BYTES:
        return False
    if _is_high_s(signature):
        return False
    r = int.from_bytes(signature[:P256_SCALAR_BYTES], "big")
    s = int.from_bytes(signature[P256_SCALAR_BYTES:], "big")
    if r == 0 or r >= P256_N or s == 0:
        return False
    try:
        pub.verify(encode_dss_signature(r, s), message, ec.ECDSA(hashes.SHA256()))
        return True
    except (InvalidSignature, ValueError):
        return False


def _verify_es256_coords(
    x_b64: str, y_b64: str, signature: bytes, message: bytes
) -> bool:
    try:
        x_bytes = base64url_to_bytes(x_b64)
        y_bytes = base64url_to_bytes(y_b64)
        if len(x_bytes) != P256_SCALAR_BYTES or len(y_bytes) != P256_SCALAR_BYTES:
            return False
        pub = ec.EllipticCurvePublicNumbers(
            int.from_bytes(x_bytes, "big"),
            int.from_bytes(y_bytes, "big"),
            ec.SECP256R1(),
        ).public_key()
    except (TollwayError, ValueError):
        return False
    return _verify_es256_public_key(pub, signature, message)


class EcdsaP256Verifier:
    """Verify ES256 (low-S IEEE P1363) signatures against trusted P-256 keys."""

    def __init__(self, entries: Mapping[str, Mapping[str, str]]) -> None:
        self._keys: dict[str, tuple[str, str]] = {
            kid: (str(coords["x"]), str(coords["y"]))
            for kid, coords in entries.items()
            if "x" in coords and "y" in coords
        }

    @classmethod
    def for_signer(cls, signer: EcdsaP256Signer) -> EcdsaP256Verifier:
        """Build a verifier trusting ``signer``'s public coordinates."""
        return cls({signer.key_id: signer.public_jwk_coords})

    def verify(self, sig_input: SignatureInput) -> bool:
        """Return True when the signature is valid low-S ES256."""
        if sig_input.algorithm != ES256_ALGORITHM:
            return False
        coords = self._keys.get(sig_input.key_id)
        if coords is None:
            return False
        return _verify_es256_coords(
            coords[0], coords[1], sig_input.signature, sig_input.message
        )


class KeySetVerifier:
    """Verify receipts against a Tollway key-set document (Ed25519 + ES256)."""

    def __init__(self, document: Mapping[str, Any]) -> None:
        if not isinstance(document, Mapping):
            raise TollwayError("invalid-key-set", "key-set document must be an object")
        unknown = set(document.keys()) - _KEY_SET_DOC_FIELDS
        if unknown:
            raise TollwayError(
                "invalid-key-set",
                f"key-set document has unexpected field(s) "
                f"{', '.join(sorted(map(str, unknown)))}",
            )
        if "issuedAt" in document:
            _parse_strict_iso_ms(document["issuedAt"], "issuedAt")
        if "expiresAt" in document:
            _parse_strict_iso_ms(document["expiresAt"], "expiresAt")
        keys_raw = document.get("keys")
        if not isinstance(keys_raw, list):
            raise TollwayError("invalid-key-set", "key-set document must have keys")
        self._entries: dict[str, _ValidatedKeyEntry] = {}
        for index, raw_entry in enumerate(keys_raw):
            entry = _parse_key_entry(raw_entry, index)
            if entry.kid in self._entries:
                raise TollwayError("invalid-key-set", f"duplicate kid {entry.kid}")
            self._entries[entry.kid] = entry

    def check(self, sig_input: SignatureInput) -> SignatureCheck:
        """Check signature, algorithm binding, and key status."""
        if not is_receipt_algorithm(sig_input.algorithm):
            return SignatureCheck(
                valid=False,
                reason=f"algorithm {sig_input.algorithm} is not supported",
            )
        entry = self._entries.get(sig_input.key_id)
        if entry is None:
            return SignatureCheck(valid=False, reason=f"unknown key {sig_input.key_id}")
        if canonical_algorithm(entry.alg) != canonical_algorithm(sig_input.algorithm):
            return SignatureCheck(
                valid=False,
                reason=f"key {sig_input.key_id} is bound to {entry.alg}, "
                f"not {sig_input.algorithm}",
            )
        status = entry.status
        if status.state == "revoked":
            return SignatureCheck(
                valid=False, reason=f"key {sig_input.key_id} is revoked"
            )
        if status.state == "retired":
            issued_ms = _read_issued_at_ms(sig_input.message)
            if status.retired_ms is None or issued_ms is None:
                return SignatureCheck(
                    valid=False,
                    reason=f"key {sig_input.key_id} is retired and issuedAt "
                    "is unreadable",
                )
            if issued_ms >= status.retired_ms:
                return SignatureCheck(
                    valid=False,
                    reason=f"key {sig_input.key_id} was retired at "
                    f"{status.retired_at}, before this receipt was issued",
                )
        elif status.state != "active":
            return SignatureCheck(
                valid=False,
                reason=f"key {sig_input.key_id} has unsupported status {status.state}",
            )
        if entry.kty == "OKP" and isinstance(
            entry.public_key, ed25519.Ed25519PublicKey
        ):
            if len(sig_input.signature) != 64:
                ok = False
            else:
                try:
                    entry.public_key.verify(sig_input.signature, sig_input.message)
                    ok = True
                except (InvalidSignature, ValueError):
                    ok = False
        elif entry.kty == "EC" and isinstance(
            entry.public_key, ec.EllipticCurvePublicKey
        ):
            ok = _verify_es256_public_key(
                entry.public_key, sig_input.signature, sig_input.message
            )
        else:
            ok = False
        return (
            SignatureCheck(valid=True)
            if ok
            else SignatureCheck(valid=False, reason="signature does not verify")
        )

    def verify(self, sig_input: SignatureInput) -> bool:
        """Boolean form of ``check``."""
        return self.check(sig_input).valid


def _read_issued_at_ms(message: bytes) -> int | None:
    try:
        parsed = json.loads(message.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        return None
    if not isinstance(parsed, dict) or not isinstance(parsed.get("issuedAt"), str):
        return None
    return _parse_iso_ms(parsed["issuedAt"])


def build_receipt(
    *,
    payer: str,
    payee: str,
    amount: str,
    asset: str,
    resource: str,
    model: str,
    settlement: dict[str, Any],
    network: str,
    id: str | None = None,
    issued_at: str | None = None,
    offer_hash: str | None = None,
    method: str | None = None,
    expires_at: str | None = None,
) -> dict[str, Any]:
    """Build and validate a v1 or v2 receipt body."""
    is_v2 = offer_hash is not None and method is not None
    if not is_v2 and (
        offer_hash is not None or method is not None or expires_at is not None
    ):
        present = [
            name
            for name, val in (
                ("offerHash", offer_hash),
                ("method", method),
                ("expiresAt", expires_at),
            )
            if val is not None
        ]
        raise TollwayError(
            "invalid-receipt",
            f"a v2 receipt needs both offerHash and method; got only "
            f"{', '.join(present)}",
        )
    body: dict[str, Any] = {
        "version": 2 if is_v2 else 1,
        "id": id or str(uuid.uuid4()),
        "payer": payer,
        "payee": payee,
        "amount": amount,
        "asset": asset,
        "resource": resource,
        "model": model,
        "settlement": dict(settlement),
        "network": network,
        "issuedAt": issued_at or _iso_now(),
    }
    if is_v2:
        body["offerHash"] = offer_hash
        body["method"] = method
        if expires_at is not None:
            body["expiresAt"] = expires_at
    # Validate structural invariants using a dummy signature wrapper.
    try:
        validate_signed_receipt(
            {
                "receipt": body,
                "signature": {
                    "keyId": "check",
                    "algorithm": ED25519_ALGORITHM,
                    "value": "check",
                },
            },
            "receipt body",
        )
    except TollwayError as exc:
        raise TollwayError("invalid-receipt", exc.message, exc) from exc
    return body


def sign_receipt(body: dict[str, Any], signer: ReceiptSigner) -> dict[str, Any]:
    """Sign a receipt body over its RFC 8785 canonical bytes."""
    try:
        validate_signed_receipt(
            {
                "receipt": body,
                "signature": {
                    "keyId": signer.key_id,
                    "algorithm": signer.algorithm,
                    "value": "check",
                },
            },
            "receipt body",
        )
    except TollwayError as exc:
        raise TollwayError("invalid-receipt", exc.message, exc) from exc
    sig_bytes = signer.sign(canonical_bytes(body))
    return {
        "receipt": body,
        "signature": {
            "keyId": signer.key_id,
            "algorithm": signer.algorithm,
            "value": bytes_to_base64url(sig_bytes),
        },
    }


def _check_signature(
    verifier: ReceiptVerifier, sig_input: SignatureInput
) -> SignatureCheck:
    try:
        check_fn = getattr(verifier, "check", None)
        if callable(check_fn):
            result = check_fn(sig_input)
            if isinstance(result, SignatureCheck):
                return result
        ok = verifier.verify(sig_input)
        return (
            SignatureCheck(valid=True)
            if ok
            else SignatureCheck(
                valid=False,
                reason="signature does not verify against any trusted key",
            )
        )
    except Exception as exc:
        return SignatureCheck(valid=False, reason=f"the verifier failed: {exc}")


def verify_receipt(
    candidate: Any,
    verifier: ReceiptVerifier,
    *,
    now: int | str | datetime | None = None,
) -> ReceiptVerification:
    """Strictly validate and verify a signed receipt against ``verifier``.

    Never raises: returns ``ReceiptVerification(valid=False, reason=...)`` on
    any schema, encoding, signature, key-status, or expiry failure.
    """
    try:
        parsed = validate_signed_receipt(candidate, "receipt")
    except TollwayError as exc:
        return ReceiptVerification(valid=False, reason=exc.message)

    receipt = parsed["receipt"]
    signature = parsed["signature"]
    try:
        sig_bytes = base64url_to_bytes(signature["value"])
    except TollwayError:
        return ReceiptVerification(
            valid=False, reason="signature.value is not base64url"
        )

    check = _check_signature(
        verifier,
        SignatureInput(
            message=canonical_bytes(receipt),
            signature=sig_bytes,
            key_id=signature["keyId"],
            algorithm=signature["algorithm"],
        ),
    )
    if not check.valid:
        return ReceiptVerification(valid=False, reason=check.reason)

    # Check expiry after signature, matching packages/core/src/receipt/receipt.ts.
    if receipt["version"] == 2 and "expiresAt" in receipt:
        expires_ms = _parse_iso_ms(receipt["expiresAt"])
        now_ms = _resolve_now_ms(now)
        if expires_ms is not None and now_ms >= expires_ms:
            return ReceiptVerification(valid=False, reason="receipt expired")

    return ReceiptVerification(valid=True, receipt=parsed)


def _resolve_now_ms(now: int | str | datetime | None) -> int:
    if now is None:
        return int(round(datetime.now(UTC).timestamp() * 1000))
    if isinstance(now, int):
        return now
    if isinstance(now, datetime):
        return int(round(now.timestamp() * 1000))
    parsed = _parse_iso_ms(now)
    if parsed is None:
        raise TollwayError("invalid-receipt", f"invalid timestamp: {now!r}")
    return parsed
