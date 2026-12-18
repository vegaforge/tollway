"""In-memory settlement cache for the Tollway Python SDK.

Ports packages/server/src/cache.ts (the in-memory implementation only).
The cache deduplicates concurrent settlements, so the same payment is settled
at most once inside one process. For multi-process deployments replace this
with a shared-store implementation that satisfies the SettlementCache protocol.
"""

from __future__ import annotations

import time
from collections import OrderedDict
from typing import Any, Protocol, runtime_checkable

# ---------------------------------------------------------------------------
# Protocol and types
# ---------------------------------------------------------------------------


class SettlementEntry:
    """What the cache remembers about a settled payment."""

    __slots__ = ("receipt", "method")

    def __init__(self, receipt: dict[str, Any], method: str | None) -> None:
        self.receipt = receipt
        self.method = method


@runtime_checkable
class SettlementCache(Protocol):
    """Async idempotency cache keyed by settlement model and nonce."""

    async def get(self, key: str) -> SettlementEntry | None: ...

    async def set(self, key: str, entry: SettlementEntry) -> None: ...

    async def set_many(self, keys: list[str], entry: SettlementEntry) -> None: ...


# ---------------------------------------------------------------------------
# In-memory implementation
# ---------------------------------------------------------------------------


_DEFAULT_MAX_ENTRIES = 10_000
_DEFAULT_TTL_S = 30.0


class InMemorySettlementCache:
    """TTL-evicting, size-capped in-memory settlement cache.

    Entries live in an OrderedDict (insertion order). Every `set` sweeps
    expired entries from the oldest end, then evicts while still over the
    cap. There is no background timer.
    """

    def __init__(
        self,
        ttl_seconds: float = _DEFAULT_TTL_S,
        max_entries: int = _DEFAULT_MAX_ENTRIES,
    ) -> None:
        if max_entries < 1:
            raise ValueError(
                f"max_entries must be a positive integer, got {max_entries}"
            )
        self._ttl = ttl_seconds
        self._max = max_entries
        # key -> (entry, expires_at)
        self._store: OrderedDict[str, tuple[SettlementEntry, float]] = OrderedDict()

    def _now(self) -> float:
        return time.monotonic()

    def _sweep_expired(self, now: float) -> None:
        for key in list(self._store):
            _, expires_at = self._store[key]
            if expires_at > now:
                break
            del self._store[key]

    def _evict_while_full(self) -> None:
        while len(self._store) >= self._max:
            self._store.popitem(last=False)

    def _store_entry(self, key: str, entry: SettlementEntry, now: float) -> None:
        # Delete first to move an overwritten key to the newest end.
        self._store.pop(key, None)
        self._sweep_expired(now)
        self._evict_while_full()
        self._store[key] = (entry, now + self._ttl)

    async def get(self, key: str) -> SettlementEntry | None:
        item = self._store.get(key)
        if item is None:
            return None
        entry, expires_at = item
        if expires_at <= self._now():
            del self._store[key]
            return None
        return entry

    async def set(self, key: str, entry: SettlementEntry) -> None:
        self._store_entry(key, entry, self._now())

    async def set_many(self, keys: list[str], entry: SettlementEntry) -> None:
        now = self._now()
        for key in keys:
            self._store_entry(key, entry, now)


def create_in_memory_settlement_cache(
    ttl_seconds: float = _DEFAULT_TTL_S,
    max_entries: int = _DEFAULT_MAX_ENTRIES,
) -> InMemorySettlementCache:
    """Create an in-memory settlement cache.

    Args:
        ttl_seconds: How long each entry lives. Default 30 s.
        max_entries: Maximum entries before the oldest is evicted. Default 10 000.
    """
    return InMemorySettlementCache(ttl_seconds=ttl_seconds, max_entries=max_entries)
