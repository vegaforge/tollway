"""Tests for tollway.client (#422)."""

from __future__ import annotations

import httpx
import pytest

from tollway.client import AsyncPaymentTransport


def _handler(request: httpx.Request) -> httpx.Response:
    if request.headers.get("payment-signature") == "paid-sig":
        return httpx.Response(200, text="ok")
    return httpx.Response(402, text="pay up")


@pytest.mark.asyncio
async def test_retries_with_payment_header_on_402() -> None:
    mock_transport = httpx.MockTransport(_handler)

    async def pay_402(response: httpx.Response, request: httpx.Request) -> str:
        assert response.status_code == 402
        return "paid-sig"

    transport = AsyncPaymentTransport(mock_transport, pay_402)
    async with httpx.AsyncClient(transport=transport) as client:
        response = await client.get("https://example.com/resource")

    assert response.status_code == 200
    assert response.text == "ok"


@pytest.mark.asyncio
async def test_gives_up_returns_the_402_when_pay_402_declines() -> None:
    mock_transport = httpx.MockTransport(_handler)

    async def pay_402(response: httpx.Response, request: httpx.Request) -> str | None:
        return None

    transport = AsyncPaymentTransport(mock_transport, pay_402)
    async with httpx.AsyncClient(transport=transport) as client:
        response = await client.get("https://example.com/resource")

    assert response.status_code == 402
