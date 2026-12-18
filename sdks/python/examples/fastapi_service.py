"""Paid ASGI/FastAPI service example backed by a mock facilitator (#429).

Demonstrates mounting ``PaywallASGIMiddleware`` in front of an ASGI application
(such as Starlette or FastAPI), challenging unpaid requests with HTTP 402, and
settling paid requests with a signed ``TOLLWAY-RECEIPT`` response header.
"""

from __future__ import annotations

import asyncio
import base64
import json
from typing import Any

import httpx

from tollway import decode_header, read_header, verify_receipt
from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.headers import TOLLWAY_RECEIPT_HEADER
from tollway.receipt import Ed25519Signer, Ed25519Verifier, sign_receipt

ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA"
PAYEE = "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM"
PAYER = "GPAYER4FQMHOXSP5XGSAK5JRTVLWJUJHLAI6NTGCIWBYLBH2F4QRAFXN"


class _MockFacilitator:
    async def verify(self, verify_input: VerifyInput) -> VerifyResultValid:
        nonce = str(verify_input.payment.get("nonce", "svc-1"))
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResultOk:
        return SettleResultOk(settled=True, tx_hash="f" * 64)


def build_app(signer: Ed25519Signer) -> PaywallASGIMiddleware:
    """Wrap an ASGI endpoint (compatible with FastAPI/Starlette) with a Paywall."""

    async def _sign(body: dict[str, Any]) -> dict[str, Any]:
        return sign_receipt(body, signer)

    paywall = create_paywall(
        PaywallConfig(
            amount="10000",
            asset=ASSET,
            pay_to=PAYEE,
            network="testnet",
            facilitator=_MockFacilitator(),  # type: ignore[arg-type]
            receipt_signer=_sign,
        )
    )

    async def _endpoint(scope: Any, receive: Any, send: Any) -> None:
        receipt = scope.get("state", {}).get("tollway_receipt", {})
        body = json.dumps(
            {
                "path": scope.get("path"),
                "payer": receipt.get("receipt", {}).get("payer"),
                "result": "premium market snapshot",
            }
        ).encode("utf-8")
        await send(
            {
                "type": "http.response.start",
                "status": 200,
                "headers": [(b"content-type", b"application/json")],
            }
        )
        await send({"type": "http.response.body", "body": body})

    return PaywallASGIMiddleware(_endpoint, paywall)


async def main() -> dict[str, Any]:
    signer = Ed25519Signer.generate(key_id="fastapi-demo-key")
    verifier = Ed25519Verifier.for_signer(signer)
    app = build_app(signer)

    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app),
        base_url="https://service.example.test",
    ) as client:
        unpaid = await client.get("/v1/snapshot")
        assert unpaid.status_code == 402

        sig_header = base64.b64encode(
            json.dumps({"nonce": "fastapi-1"}).encode("utf-8")
        ).decode("ascii")
        paid = await client.get(
            "/v1/snapshot", headers={"PAYMENT-SIGNATURE": sig_header}
        )
        assert paid.status_code == 200

        raw_receipt = read_header(dict(paid.headers), TOLLWAY_RECEIPT_HEADER)
        assert raw_receipt is not None
        verified = verify_receipt(decode_header(raw_receipt), verifier)
        assert verified.valid and verified.receipt is not None

        summary = {
            "unpaidStatus": unpaid.status_code,
            "paidStatus": paid.status_code,
            "body": paid.json(),
            "receiptId": verified.receipt["receipt"]["id"],
        }
        print("FastAPI/ASGI service demo:", summary)
        return summary


if __name__ == "__main__":
    asyncio.run(main())
