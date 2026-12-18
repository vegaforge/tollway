"""MPP channel client for the Tollway Python SDK.

Ports the core channel lifecycle manager from packages/channels/src/manager.ts.

ChannelManager opens payment channels, tracks cumulative commitments, and
closes channels. Commitments are monotonic and cannot exceed the deposit.
State lives in an in-memory store by default; pass a custom ChannelStore
for persistence.

Error codes used:
  - commitment-exceeds-deposit: a commit would exceed the channel deposit.
  - commitment-conflict: a concurrent writer changed the channel first.
  - channel-not-found: the channel id is unknown.
  - channel-not-open: a commit on a non-open channel.
  - channel-already-closed: a close on a channel that is already closing/closed.
"""

from __future__ import annotations

import asyncio
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import Any, Protocol

from .errors import TollwayError

# ---------------------------------------------------------------------------
# Domain types
# ---------------------------------------------------------------------------

# 'open' | 'closing' | 'closed' | 'recovering' | 'recovered' | 'settlement-mismatched'
ChannelStatus = str


@dataclass
class Channel:
    id: str
    counterparty: str
    asset: str
    deposit: str
    committed: str
    sequence: int
    status: ChannelStatus
    network: str
    open_tx_hash: str
    opened_at: str
    last_commit_at: str | None = None
    settlement_tx_hash: str | None = None
    returned_remainder: str | None = None


@dataclass
class Commitment:
    channel_id: str
    sequence: int
    cumulative_amount: str
    commitment: str


@dataclass
class OpenChannelInput:
    counterparty: str
    asset: str
    deposit: str
    network: str


@dataclass
class CloseResult:
    channel_id: str
    settlement_tx_hash: str
    returned_remainder: str


# ---------------------------------------------------------------------------
# Error classes
# ---------------------------------------------------------------------------


class ChannelNotFoundError(TollwayError):
    def __init__(self, channel_id: str) -> None:
        super().__init__(
            "channel-not-found",
            f'channel "{channel_id}" is not tracked by this manager',
        )
        self.channel_id = channel_id


class ChannelNotOpenError(TollwayError):
    def __init__(self, channel_id: str, status: str) -> None:
        super().__init__(
            "channel-not-open",
            f'channel "{channel_id}" is in status "{status}";'
            ' commit requires status "open"',
        )
        self.channel_id = channel_id
        self.channel_status = status


class ChannelAlreadyClosedError(TollwayError):
    def __init__(self, channel_id: str, status: str) -> None:
        super().__init__(
            "channel-already-closed",
            f'channel "{channel_id}" cannot be closed from status "{status}"',
        )
        self.channel_id = channel_id
        self.channel_status = status


class CommitmentExceedsDepositError(TollwayError):
    def __init__(self, channel_id: str, attempted: str, deposit: str) -> None:
        super().__init__(
            "commitment-exceeds-deposit",
            f'commit on channel "{channel_id}" would advance'
            f" cumulative to {attempted},"
            f" which exceeds the channel deposit of {deposit}",
        )
        self.channel_id = channel_id
        self.attempted_cumulative = attempted
        self.deposit = deposit


class CommitmentConflictError(TollwayError):
    def __init__(
        self, channel_id: str, field_name: str, expected: str, actual: str
    ) -> None:
        super().__init__(
            "commitment-conflict",
            f'channel "{channel_id}" {field_name} is "{actual}", '
            f'not the expected "{expected}"; another writer changed it first',
        )
        self.channel_id = channel_id
        self.conflict_field = field_name
        self.expected = expected
        self.actual = actual


# ---------------------------------------------------------------------------
# Adapter protocol
# ---------------------------------------------------------------------------


class ChannelAdapter(Protocol):
    """The on-chain adapter the manager delegates to for I/O."""

    async def open_channel(
        self,
        counterparty: str,
        asset: str,
        deposit: str,
        network: str,
    ) -> dict[str, Any]:
        """Return {'channelId': str, 'openTxHash': str}."""
        ...

    async def sign_commitment(
        self,
        channel_id: str,
        cumulative_amount: str,
        network: str,
    ) -> dict[str, Any]:
        """Return {'commitment': str} (the signed blob)."""
        ...

    async def close_channel(
        self,
        channel_id: str,
        network: str,
        cumulative_amount: str,
        commitment: str,
        deposit: str,
    ) -> dict[str, Any]:
        """Return dict with settlementTxHash, returnedRemainder, settledAmount."""
        ...


# ---------------------------------------------------------------------------
# In-memory store
# ---------------------------------------------------------------------------


class _MemoryStore:
    def __init__(self) -> None:
        self._channels: dict[str, Channel] = {}
        self._commitments: dict[str, list[Commitment]] = {}

    def get_channel(self, channel_id: str) -> Channel | None:
        return self._channels.get(channel_id)

    def put_channel(self, channel: Channel) -> None:
        self._channels[channel.id] = channel

    def list_commitments(self, channel_id: str) -> list[Commitment]:
        return list(self._commitments.get(channel_id, []))

    def append_commitment(
        self,
        commitment: Commitment,
        expected_sequence: int,
        expected_status: str,
    ) -> None:
        channel = self._channels.get(commitment.channel_id)
        if channel is None:
            raise ChannelNotFoundError(commitment.channel_id)
        if channel.status != expected_status:
            raise CommitmentConflictError(
                commitment.channel_id, "status", expected_status, channel.status
            )
        if channel.sequence != expected_sequence:
            raise CommitmentConflictError(
                commitment.channel_id,
                "sequence",
                str(expected_sequence),
                str(channel.sequence),
            )
        channel.sequence = commitment.sequence
        channel.committed = commitment.cumulative_amount
        channel.last_commit_at = _now_iso()
        self._commitments.setdefault(commitment.channel_id, []).append(commitment)

    def update_channel(self, channel_id: str, **kwargs: Any) -> None:
        channel = self._channels.get(channel_id)
        if channel is None:
            raise ChannelNotFoundError(channel_id)
        for k, v in kwargs.items():
            setattr(channel, k, v)


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

_AMOUNT_RE = __import__("re").compile(r"^[0-9]+$")


def _parse_amount(value: str, field_name: str) -> int:
    if not _AMOUNT_RE.match(value):
        raise TollwayError(
            "invalid-amount",
            f'{field_name} "{value}" is not a valid non-negative integer string',
        )
    return int(value)


def _now_iso() -> str:
    return datetime.now(UTC).isoformat()


# ---------------------------------------------------------------------------
# Channel manager
# ---------------------------------------------------------------------------


class ChannelManager:
    """MPP channel lifecycle manager.

    Open channels, sign cumulative commitments (monotonic, never exceeding the
    deposit), and close them. Each channel's operations are serialised with an
    asyncio.Lock so concurrent commits cannot race.
    """

    def __init__(
        self,
        adapter: ChannelAdapter,
        store: _MemoryStore | None = None,
    ) -> None:
        self._adapter = adapter
        self._store = store or _MemoryStore()
        self._channel_locks: dict[str, asyncio.Lock] = {}

    def _lock_for(self, channel_id: str) -> asyncio.Lock:
        if channel_id not in self._channel_locks:
            self._channel_locks[channel_id] = asyncio.Lock()
        return self._channel_locks[channel_id]

    async def open(self, input: OpenChannelInput) -> Channel:
        """Open a new payment channel on-chain and track it."""
        deposit = _parse_amount(input.deposit, "deposit")
        if deposit == 0:
            raise TollwayError("invalid-amount", 'deposit "0" must be positive')

        result = await self._adapter.open_channel(
            counterparty=input.counterparty,
            asset=input.asset,
            deposit=input.deposit,
            network=input.network,
        )

        channel = Channel(
            id=result["channelId"],
            counterparty=input.counterparty,
            asset=input.asset,
            deposit=input.deposit,
            committed="0",
            sequence=-1,
            status="open",
            network=input.network,
            open_tx_hash=result["openTxHash"],
            opened_at=_now_iso(),
        )
        self._store.put_channel(channel)
        return channel

    async def commit(self, channel_id: str, amount: str) -> Commitment:
        """Sign a cumulative commitment increment.

        Raises CommitmentExceedsDepositError when the new cumulative would
        exceed the deposit, and CommitmentConflictError on a concurrent write.
        """
        delta = _parse_amount(amount, "amount")
        if delta == 0:
            raise TollwayError("invalid-amount", 'amount "0" must be positive')

        async with self._lock_for(channel_id):
            channel = self._store.get_channel(channel_id)
            if channel is None:
                raise ChannelNotFoundError(channel_id)
            if channel.status != "open":
                raise ChannelNotOpenError(channel_id, channel.status)

            committed = _parse_amount(channel.committed, "committed")
            deposit = _parse_amount(channel.deposit, "deposit")
            next_cumulative = committed + delta

            if next_cumulative > deposit:
                raise CommitmentExceedsDepositError(
                    channel_id, str(next_cumulative), channel.deposit
                )

            next_sequence = channel.sequence + 1
            cumulative_str = str(next_cumulative)

            signed = await self._adapter.sign_commitment(
                channel_id=channel_id,
                cumulative_amount=cumulative_str,
                network=channel.network,
            )

            commitment = Commitment(
                channel_id=channel_id,
                sequence=next_sequence,
                cumulative_amount=cumulative_str,
                commitment=signed["commitment"],
            )

            self._store.append_commitment(
                commitment,
                expected_sequence=channel.sequence,
                expected_status="open",
            )
            return commitment

    async def get(self, channel_id: str) -> Channel | None:
        """Return the channel or None if unknown."""
        return self._store.get_channel(channel_id)

    async def list_commitments(self, channel_id: str) -> list[Commitment]:
        """Return all commitments for a channel in sequence order."""
        channel = self._store.get_channel(channel_id)
        if channel is None:
            raise ChannelNotFoundError(channel_id)
        return self._store.list_commitments(channel_id)

    async def close(self, channel_id: str) -> CloseResult:
        """Close an open channel on-chain and record the settlement."""
        async with self._lock_for(channel_id):
            channel = self._store.get_channel(channel_id)
            if channel is None:
                raise ChannelNotFoundError(channel_id)
            if channel.status != "open":
                raise ChannelAlreadyClosedError(channel_id, channel.status)

            # Mark closing before the on-chain call.
            self._store.update_channel(channel_id, status="closing")
            commitments = self._store.list_commitments(channel_id)
            latest = commitments[-1] if commitments else None
            cumulative_amount = latest.cumulative_amount if latest else "0"
            commitment_blob = latest.commitment if latest else ""

            try:
                result = await self._adapter.close_channel(
                    channel_id=channel_id,
                    network=channel.network,
                    cumulative_amount=cumulative_amount,
                    commitment=commitment_blob,
                    deposit=channel.deposit,
                )
            except Exception:
                # Leave in 'closing'; operator must resume.
                raise

            self._store.update_channel(
                channel_id,
                status="closed",
                settlement_tx_hash=result["settlementTxHash"],
                returned_remainder=result["returnedRemainder"],
            )
            return CloseResult(
                channel_id=channel_id,
                settlement_tx_hash=result["settlementTxHash"],
                returned_remainder=result["returnedRemainder"],
            )
