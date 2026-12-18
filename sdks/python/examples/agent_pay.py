"""Paying agent example using Tollway's httpx client, policy, and receipt store (#429).

Runs offline against a local Paywall gate and mock facilitator so it executes
deterministically in CI. Replace ``_MockFacilitator`` and ``_sign_payment``
with a live facilitator URL and Stellar keypair signer in production.
"""

from __future__ import annotations

import asyncio
import base64
import json
import tempfile
from pathlib import Path
from typing import Any

import httpx

from tollway import (
    PaymentIntent,
    SqliteReceiptStore,
    create_policy_engine,
    decode_header,
    offer_from_challenge,
    read_header,
    run_offer_checks,
    spent_since,
    verify_receipt,
)
from tollway.asgi import PaywallASGIMiddleware
from tollway.client import create_client
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.headers import TOLLWAY_RECEIPT_HEADER, encode_x402_header
from tollway.offer_checks import OfferChecks
from tollway.receipt import Ed25519Signer, Ed25519Verifier, sign_receipt

ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA"
PAYEE = "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM"
PAYER = "GPAYER4FQMHOXSP5XGSAK5JRTVLWJUJHLAI6NTGCIWBYLBH2F4QRAFXN"


class _MockFacilitator:
    async def verify(self, verify_input: VerifyInput) -> VerifyResultValid:
        nonce = str(verify_input.payment.get("nonce", "agent-1"))
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResultOk:
        return SettleResultOk(settled=True, tx_hash="e" * 64)


async def main() -> dict[str, Any]:
    signer = Ed25519Signer.generate(key_id="service-key")
    verifier = Ed25519Verifier.for_signer(signer)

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

    async def _service(scope: Any, receive: Any, send: Any) -> None:
        await send(
            {
                "type": "http.response.start",
                "status": 200,
                "headers": [(b"content-type", b"application/json")],
            }
        )
        await send(
            {
                "type": "http.response.body",
                "body": b'{"quote":"XLM/USDC","price":"0.12"}',
            }
        )

    policy = create_policy_engine({"budgets": {"daily": "50000"}})
    checks = OfferChecks(max_amount={ASSET: "25000"})

    async def _pay_402(response: httpx.Response, request: httpx.Request) -> str | None:
        payload = json.loads((await response.aread()).decode("utf-8"))
        for entry in payload.get("accepts", []):
            if entry.get("network") == "testnet":
                entry["network"] = "stellar:testnet"
        offer = offer_from_challenge(
            402,
            {"PAYMENT-REQUIRED": encode_x402_header(payload)},
            str(request.url),
            "testnet",
        )
        run_offer_checks(offer, str(request.url), "testnet", checks)
        intent = PaymentIntent(
            payee=offer.pay_to,
            resource=offer.resource,
            amount=offer.amount,
            asset=offer.asset,
            model="x402",
        )
        decision = policy.decide(intent)
        if not decision.allowed:
            return None
        policy.record(intent)
        return base64.b64encode(json.dumps({"nonce": "agent-1"}).encode()).decode(
            "ascii"
        )

    transport = httpx.ASGITransport(app=PaywallASGIMiddleware(_service, paywall))
    async with create_client(_pay_402, transport=transport) as client:
        resp = await client.get("https://api.example.test/quotes/latest")
        assert resp.status_code == 200
        raw_receipt = read_header(dict(resp.headers), TOLLWAY_RECEIPT_HEADER)
        assert raw_receipt is not None
        verified = verify_receipt(decode_header(raw_receipt), verifier)
        assert verified.valid and verified.receipt is not None

        with tempfile.TemporaryDirectory() as tmp:
            with SqliteReceiptStore(str(Path(tmp) / "agent.db")) as store:
                store.put(verified.receipt)
                total = spent_since(
                    store.spend_history(), asset=ASSET, since="2020-01-01T00:00:00.000Z"
                )
                summary = {
                    "status": resp.status_code,
                    "data": resp.json(),
                    "receiptId": verified.receipt["receipt"]["id"],
                    "spent": str(total),
                }
                print("Agent paid request:", summary)
                return summary


if __name__ == "__main__":
    asyncio.run(main())
