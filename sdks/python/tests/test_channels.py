"""Tests for tollway.channels."""

from __future__ import annotations

from unittest.mock import AsyncMock, MagicMock

import pytest

from tollway.channels import (
    ChannelAlreadyClosedError,
    ChannelManager,
    ChannelNotFoundError,
    ChannelNotOpenError,
    CommitmentExceedsDepositError,
    OpenChannelInput,
)
from tollway.errors import TollwayError

# ---------------------------------------------------------------------------
# Test adapter
# ---------------------------------------------------------------------------


def _make_adapter(
    *,
    channel_id: str = "ch1",
    open_tx_hash: str = "open_tx",
    commitment: str = "commitment_blob",
    settle_tx_hash: str = "settle_tx",
    returned: str = "500000",
) -> MagicMock:
    adapter = MagicMock()
    adapter.open_channel = AsyncMock(
        return_value={"channelId": channel_id, "openTxHash": open_tx_hash}
    )
    adapter.sign_commitment = AsyncMock(return_value={"commitment": commitment})
    adapter.close_channel = AsyncMock(
        return_value={
            "settlementTxHash": settle_tx_hash,
            "returnedRemainder": returned,
            "settledAmount": "500000",
        }
    )
    return adapter


# ---------------------------------------------------------------------------
# open
# ---------------------------------------------------------------------------


class TestOpen:
    @pytest.mark.asyncio
    async def test_opens_channel(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="GCOUNTERPARTY",
                asset="CASSET",
                deposit="1000000",
                network="testnet",
            )
        )
        assert channel.id == "ch1"
        assert channel.status == "open"
        assert channel.committed == "0"
        assert channel.sequence == -1

    @pytest.mark.asyncio
    async def test_zero_deposit_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        with pytest.raises(TollwayError) as exc:
            await mgr.open(
                OpenChannelInput(
                    counterparty="G",
                    asset="C",
                    deposit="0",
                    network="testnet",
                )
            )
        assert exc.value.code == "invalid-amount"

    @pytest.mark.asyncio
    async def test_non_integer_deposit_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        with pytest.raises(TollwayError) as exc:
            await mgr.open(
                OpenChannelInput(
                    counterparty="G",
                    asset="C",
                    deposit="abc",
                    network="testnet",
                )
            )
        assert exc.value.code == "invalid-amount"


# ---------------------------------------------------------------------------
# commit
# ---------------------------------------------------------------------------


class TestCommit:
    @pytest.mark.asyncio
    async def _open_channel(self, adapter: MagicMock, deposit: str = "1000000") -> str:
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G",
                asset="C",
                deposit=deposit,
                network="testnet",
            )
        )
        return channel.id, mgr  # type: ignore[return-value]

    @pytest.mark.asyncio
    async def test_basic_commit(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        commitment = await mgr.commit(channel.id, "500000")
        assert commitment.cumulative_amount == "500000"
        assert commitment.sequence == 0
        assert commitment.commitment == "commitment_blob"

    @pytest.mark.asyncio
    async def test_monotonic_commitments(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        c1 = await mgr.commit(channel.id, "300000")
        c2 = await mgr.commit(channel.id, "200000")
        assert c1.cumulative_amount == "300000"
        assert c2.cumulative_amount == "500000"
        assert c2.sequence == 1

    @pytest.mark.asyncio
    async def test_exceeds_deposit_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        with pytest.raises(CommitmentExceedsDepositError) as exc:
            await mgr.commit(channel.id, "2000000")
        assert exc.value.code == "commitment-exceeds-deposit"

    @pytest.mark.asyncio
    async def test_zero_amount_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        with pytest.raises(TollwayError) as exc:
            await mgr.commit(channel.id, "0")
        assert exc.value.code == "invalid-amount"

    @pytest.mark.asyncio
    async def test_commit_on_unknown_channel_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        with pytest.raises(ChannelNotFoundError) as exc:
            await mgr.commit("nonexistent", "1000")
        assert exc.value.code == "channel-not-found"

    @pytest.mark.asyncio
    async def test_commit_on_closed_channel_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        await mgr.close(channel.id)
        with pytest.raises(ChannelNotOpenError) as exc:
            await mgr.commit(channel.id, "1000")
        assert exc.value.code == "channel-not-open"


# ---------------------------------------------------------------------------
# close
# ---------------------------------------------------------------------------


class TestClose:
    @pytest.mark.asyncio
    async def test_basic_close(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        result = await mgr.close(channel.id)
        assert result.channel_id == channel.id
        assert result.settlement_tx_hash == "settle_tx"

    @pytest.mark.asyncio
    async def test_close_unknown_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        with pytest.raises(ChannelNotFoundError):
            await mgr.close("bad_id")

    @pytest.mark.asyncio
    async def test_double_close_raises(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        await mgr.close(channel.id)
        with pytest.raises(ChannelAlreadyClosedError) as exc:
            await mgr.close(channel.id)
        assert exc.value.code == "channel-already-closed"


# ---------------------------------------------------------------------------
# get / list_commitments
# ---------------------------------------------------------------------------


class TestGetAndList:
    @pytest.mark.asyncio
    async def test_get_known_channel(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        got = await mgr.get(channel.id)
        assert got is not None
        assert got.id == channel.id

    @pytest.mark.asyncio
    async def test_get_unknown_returns_none(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        got = await mgr.get("unknown")
        assert got is None

    @pytest.mark.asyncio
    async def test_list_commitments_empty(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        commitments = await mgr.list_commitments(channel.id)
        assert commitments == []

    @pytest.mark.asyncio
    async def test_list_commitments_after_commit(self) -> None:
        adapter = _make_adapter()
        mgr = ChannelManager(adapter)
        channel = await mgr.open(
            OpenChannelInput(
                counterparty="G", asset="C", deposit="1000000", network="testnet"
            )
        )
        await mgr.commit(channel.id, "300000")
        commitments = await mgr.list_commitments(channel.id)
        assert len(commitments) == 1
        assert commitments[0].cumulative_amount == "300000"
