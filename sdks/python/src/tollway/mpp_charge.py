"""MPP charge settler for the Tollway Python SDK.

Ports packages/client/src/mpp-charge-settler.ts to Python.

The MppChargeSettler answers a WWW-Authenticate: Payment challenge with a
signed charge credential in Authorization: Payment ... and returns the Tollway
receipt from the response.

This module provides:
  - MppChargeSettler: answers MPP charge challenges and returns receipts.
  - create_mpp_charge_settler: factory function.

The settler is framework-agnostic and uses httpx for HTTP.
"""

from __future__ import annotations

import hashlib
import json
import re
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from typing import Any

from .errors import TollwayError

# ---------------------------------------------------------------------------
# Network mapping
# ---------------------------------------------------------------------------

MPP_NETWORK_ID: dict[str, str] = {
    "testnet": "stellar:testnet",
    "mainnet": "stellar:pubnet",
}

# ---------------------------------------------------------------------------
# Data types
# ---------------------------------------------------------------------------


@dataclass
class SettleRequest:
    """A resource to access, offer details, and the settlement model."""

    resource: str
    offer: dict[str, Any]
    model: str = "mpp-charge"


@dataclass
class SettleResult:
    """The signed receipt returned by the server."""

    receipt: dict[str, Any]
    tx_hash: str


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

_CONTRACT_ADDRESS = re.compile(r"^C[A-Z2-7]{55}$")
_CLASSIC_ASSET = re.compile(r"^([A-Za-z0-9]{1,12}):(G[A-Z2-7]{55})$")

TOLLWAY_RECEIPT_HEADER = "tollway-receipt"


def _derive_nonce(payload: str) -> str:
    """SHA-256 of the payload encoded as base64url (no padding)."""
    import base64

    digest = hashlib.sha256(payload.encode("utf-8")).digest()
    return base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")


def _parse_challenge_header(www_authenticate: str) -> dict[str, Any] | None:
    """Extract the JSON object from 'Payment <json>' in WWW-Authenticate."""
    prefix = "Payment "
    if not www_authenticate.startswith(prefix):
        return None
    try:
        parsed = json.loads(www_authenticate[len(prefix) :])
    except ValueError:
        return None
    return parsed if isinstance(parsed, dict) else None


def _read_receipt(headers: dict[str, str], resource: str) -> dict[str, Any]:
    """Read and decode TOLLWAY-RECEIPT from the response headers."""
    raw = headers.get(TOLLWAY_RECEIPT_HEADER) or headers.get(
        TOLLWAY_RECEIPT_HEADER.upper()
    )
    if not raw:
        raise TollwayError(
            "invalid-receipt",
            f"server response from {resource} carries no"
            f" {TOLLWAY_RECEIPT_HEADER} header",
        )
    import base64

    try:
        decoded = base64.urlsafe_b64decode(raw + "==").decode("utf-8")
        receipt = json.loads(decoded)
        if not isinstance(receipt, dict):
            raise ValueError("receipt is not a JSON object")
        return receipt
    except ValueError as exc:
        raise TollwayError(
            "invalid-receipt",
            f"could not decode {TOLLWAY_RECEIPT_HEADER} from {resource}: {exc}",
            exc,
        ) from exc


def _assert_receipt_matches(
    receipt: dict[str, Any], offer: dict[str, Any], resource: str
) -> None:
    body = receipt.get("receipt", {})
    problems: list[str] = []
    if body.get("model") != "mpp-charge":
        problems.append(f"model is {body.get('model')}, not mpp-charge")
    if body.get("amount") != offer.get("amount"):
        problems.append(f"amount is {body.get('amount')}, not {offer.get('amount')}")
    if body.get("payee") != offer.get("payTo"):
        problems.append(f"payee is {body.get('payee')}, not {offer.get('payTo')}")
    if body.get("network") != offer.get("network"):
        problems.append(f"network is {body.get('network')}, not {offer.get('network')}")
    if problems:
        raise TollwayError(
            "invalid-receipt",
            f"the receipt from {resource} does not match the offer:"
            f" {'; '.join(problems)}",
        )


# ---------------------------------------------------------------------------
# Settler
# ---------------------------------------------------------------------------


#: Builds the credential for a 402 challenge: (challenge, offer, resource) -> the
#: text after "Payment " in the Authorization header.
CredentialBuilder = Callable[[dict[str, Any], dict[str, Any], str], Awaitable[str]]


class MppChargeSettler:
    """Pays an mpp-charge route and returns the Tollway receipt.

    Wire format:
      1. GET resource -> 402 with WWW-Authenticate: Payment <challenge>.
      2. Build the SEP-41 transfer credential.
      3. Retry with Authorization: Payment <credential>.
      4. Read TOLLWAY-RECEIPT from the response.

    The settler never holds a key. The credential, which must carry a signed
    SEP-41 transfer for the challenge, comes from `credential_builder`, an async
    function the caller supplies: it receives the parsed challenge, the offer
    and the resource, and returns the string that follows `Payment ` in the
    `Authorization` header. A builder backed by the Stellar SDK arrives with #414's
    follow-up; until then the settler runs the flow around whatever builder it
    is given. An earlier version took a secret key and sent it to the server;
    do not write a builder that puts a secret in the credential.
    """

    def __init__(
        self,
        network: str,
        credential_builder: CredentialBuilder,
        *,
        method: str = "GET",
        receipt_header: str = TOLLWAY_RECEIPT_HEADER,
    ) -> None:
        if network not in MPP_NETWORK_ID:
            raise TollwayError(
                "payment-failed",
                f"unsupported network {network!r}; use 'testnet' or 'mainnet'",
            )
        self._network = network
        self._network_id = MPP_NETWORK_ID[network]
        self._credential_builder = credential_builder
        self._method = method
        self._receipt_header = receipt_header.lower()

    async def settle(self, request: SettleRequest) -> SettleResult:
        """Pay the resource and return the settlement receipt.

        1. Fetch the resource; expect a 402.
        2. Build a credential for the challenge.
        3. Retry with the credential.
        4. Parse and validate the receipt.
        """
        if request.model != "mpp-charge":
            raise TollwayError(
                "payment-failed",
                f"the MPP charge settler cannot settle model {request.model!r}",
            )
        offer = request.offer
        if offer.get("network") != self._network:
            raise TollwayError(
                "payment-failed",
                f"the MPP charge settler is configured for {self._network}, "
                f"but the offer is on {offer.get('network')}",
            )

        import httpx

        async with httpx.AsyncClient() as client:
            # Step 1: initial request (expect 402).
            first = await client.request(self._method, request.resource)
            if first.status_code != 402:
                raise TollwayError(
                    "payment-failed",
                    f"expected a 402 challenge from {request.resource}, "
                    f"got {first.status_code}",
                )

            # Step 2: build the credential from the challenge.
            www_auth = first.headers.get("www-authenticate", "")
            challenge = _parse_challenge_header(www_auth)
            if challenge is None:
                raise TollwayError(
                    "payment-failed",
                    f"the 402 from {request.resource}"
                    " carries no readable MPP challenge",
                )

            credential = await self._credential_builder(
                challenge, offer, request.resource
            )

            # Step 3: retry with credential.
            paid = await client.request(
                self._method,
                request.resource,
                headers={"Authorization": f"Payment {credential}"},
            )
            if paid.status_code == 402:
                raise TollwayError(
                    "payment-failed",
                    f"{request.resource} answered the MPP credential with another 402",
                )
            if not paid.is_success:
                raise TollwayError(
                    "payment-failed",
                    f"{request.resource} answered the MPP credential"
                    f" with {paid.status_code}",
                )

        # Step 4: parse receipt.
        headers_lower = {k.lower(): v for k, v in paid.headers.items()}
        receipt = _read_receipt(headers_lower, request.resource)
        _assert_receipt_matches(receipt, offer, request.resource)

        body = receipt.get("receipt", {})
        settlement = body.get("settlement", {})
        tx_hash = settlement.get("txHash", "")
        return SettleResult(receipt=receipt, tx_hash=tx_hash)


def create_mpp_charge_settler(
    network: str,
    credential_builder: CredentialBuilder,
    *,
    method: str = "GET",
    receipt_header: str = TOLLWAY_RECEIPT_HEADER,
) -> MppChargeSettler:
    """Create an MPP charge settler.

    Args:
        network: 'testnet' or 'mainnet'.
        credential_builder: Async function that builds the credential for a
            challenge. The settler holds no key itself.
        method: HTTP method for the paid request. Default 'GET'.
        receipt_header: Header the receipt arrives in. Default 'tollway-receipt'.
    """
    return MppChargeSettler(
        network=network,
        credential_builder=credential_builder,
        method=method,
        receipt_header=receipt_header,
    )
