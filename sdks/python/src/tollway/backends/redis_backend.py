"""Redis backends for Tollway settlement cache and channel state.

Settlement cache
----------------
``RedisSettlementCache`` implements the ``SettlementCache`` protocol
(packages/server/src/cache.ts) using ``redis.asyncio``.

Lock ownership follows the same design as the TypeScript
``createRedisSettlementCache``: ``acquire`` uses SET NX PX with a random
UUID token; ``renew`` and ``release`` compare that token atomically via Lua
scripts before acting, so an expired holder cannot renew or free the lock
another process now holds.

Channel store
-------------
``RedisChannelStore`` implements the ``ChannelStore`` protocol
(packages/server/src/channel-store.ts).  Each record is stored as JSON.
Compare-and-set is performed by a Lua script that checks the stored version
before writing, so two processes racing on the same channel cannot both
advance it.

No key carries a TTL.  A channel record that expired would lose the latest
voucher and make a correct close impossible.

Client injection
----------------
Both classes accept any object that satisfies the ``RedisLikeClient``
protocol, which ``redis.asyncio.Redis`` satisfies.  Tests can inject a
lightweight mock.
"""

from __future__ import annotations

import json
import uuid
from typing import Any, Protocol, runtime_checkable

DEFAULT_SETTLEMENT_KEY_PREFIX = "tollway:settlement:"
DEFAULT_SETTLEMENT_TTL_MS = 30_000
DEFAULT_CHANNEL_KEY_PREFIX = "tollway:ch:"

# ---------------------------------------------------------------------------
# Lua scripts (identical semantics to cache.ts)
# ---------------------------------------------------------------------------

_RELEASE_IF_HELD = """\
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0"""

_RENEW_IF_HELD = """\
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("PEXPIRE", KEYS[1], ARGV[2])
end
return 0"""

_SET_ALL = """\
for _, key in ipairs(KEYS) do
  redis.call("SET", key, ARGV[1], "EX", ARGV[2])
end
return #KEYS"""

# Channel compare-and-set: write only if the stored version equals expected.
_CAS_CHANNEL = """\
local raw = redis.call("GET", KEYS[1])
if raw == false then
  if ARGV[1] == "0" then
    redis.call("SET", KEYS[1], ARGV[2])
    return 1
  end
  return 0
end
local rec = cjson.decode(raw)
if tostring(rec["version"]) == ARGV[1] then
  redis.call("SET", KEYS[1], ARGV[2])
  return 1
end
return 0"""


# ---------------------------------------------------------------------------
# Protocols
# ---------------------------------------------------------------------------


@runtime_checkable
class RedisLikeClient(Protocol):
    """Structural interface satisfied by ``redis.asyncio.Redis``."""

    async def get(self, key: str) -> bytes | None: ...
    async def set(  # type: ignore[misc]
        self, key: str, value: str | bytes, **kwargs: Any
    ) -> Any: ...
    async def delete(self, *keys: str) -> Any: ...
    async def eval(  # type: ignore[misc]
        self, script: str, numkeys: int, *args: str
    ) -> Any: ...
    async def smembers(self, key: str) -> Any: ...
    async def sadd(self, key: str, *members: str) -> Any: ...


# ---------------------------------------------------------------------------
# Settlement cache
# ---------------------------------------------------------------------------


class RedisSettlementCache:
    """Redis-backed settlement idempotency cache.

    Parameters
    ----------
    client:
        A ``redis.asyncio.Redis`` instance (or compatible mock).
    ttl_ms:
        Entry TTL in milliseconds.  Defaults to 30 s.
    key_prefix:
        Key namespace.  Locks live under ``<key_prefix>lock:``.
    """

    def __init__(
        self,
        client: RedisLikeClient,
        *,
        ttl_ms: int = DEFAULT_SETTLEMENT_TTL_MS,
        key_prefix: str = DEFAULT_SETTLEMENT_KEY_PREFIX,
    ) -> None:
        self._client = client
        self._ttl_ms = ttl_ms
        self._key_prefix = key_prefix
        self._ttl_seconds = max(1, (ttl_ms + 999) // 1000)

    # -- helpers --

    def _key(self, key: str) -> str:
        return f"{self._key_prefix}{key}"

    def _lock_key(self, key: str) -> str:
        return f"{self._key_prefix}lock:{key}"

    # -- SettlementCache interface --

    async def get(self, key: str) -> dict[str, Any] | None:
        raw = await self._client.get(self._key(key))
        if raw is None:
            return None
        try:
            return json.loads(raw)
        except (json.JSONDecodeError, ValueError):
            return None

    async def set(self, key: str, entry: dict[str, Any]) -> None:
        await self._client.set(
            self._key(key),
            json.dumps(entry),
            ex=self._ttl_seconds,
        )

    async def set_many(
        self, keys: list[str], entry: dict[str, Any]
    ) -> None:
        if not keys:
            return
        prefixed = [self._key(k) for k in keys]
        await self._client.eval(
            _SET_ALL,
            len(prefixed),
            *prefixed,
            json.dumps(entry),
            str(self._ttl_seconds),
        )

    async def acquire(self, key: str, ttl_ms: int) -> dict[str, str] | bool:
        """Take an exclusive lock.  Returns ``{"token": ...}`` or ``False``."""
        token = str(uuid.uuid4())
        lock_ms = max(1, ttl_ms)
        result = await self._client.set(
            self._lock_key(key),
            token,
            px=lock_ms,
            nx=True,
        )
        return {"token": token} if result else False

    async def renew(
        self, key: str, lock: dict[str, str], ttl_ms: int
    ) -> bool:
        lock_ms = max(1, ttl_ms)
        result = await self._client.eval(
            _RENEW_IF_HELD,
            1,
            self._lock_key(key),
            lock["token"],
            str(lock_ms),
        )
        return bool(result == 1)

    async def release(self, key: str, lock: dict[str, str]) -> bool:
        result = await self._client.eval(
            _RELEASE_IF_HELD,
            1,
            self._lock_key(key),
            lock["token"],
        )
        return bool(result == 1)


# ---------------------------------------------------------------------------
# Channel store
# ---------------------------------------------------------------------------


class RedisChannelStore:
    """Redis-backed channel state store.

    Records are stored as JSON strings.  ``compare_and_set`` uses a Lua
    script so the check and the write are atomic.

    Parameters
    ----------
    client:
        A ``redis.asyncio.Redis`` instance (or compatible mock).
    key_prefix:
        Key namespace for channel records.  An index set at
        ``<key_prefix>index`` backs the ``list()`` operation.
    """

    def __init__(
        self,
        client: RedisLikeClient,
        *,
        key_prefix: str = DEFAULT_CHANNEL_KEY_PREFIX,
    ) -> None:
        self._client = client
        self._prefix = key_prefix
        self._index_key = f"{key_prefix}index"

    def _record_key(self, channel_id: str) -> str:
        return f"{self._prefix}{channel_id}"

    async def get(self, channel_id: str) -> dict[str, Any] | None:
        raw = await self._client.get(self._record_key(channel_id))
        if raw is None:
            return None
        try:
            return json.loads(raw)
        except (json.JSONDecodeError, ValueError):
            return None

    async def compare_and_set(
        self,
        channel_id: str,
        expected_version: int,
        next_record: dict[str, Any],
    ) -> bool:
        """Write *next_record* only when the stored version equals *expected_version*.

        Returns True when the write landed, False when the check failed.
        """
        if (
            next_record.get("channelId") != channel_id
            or next_record.get("version") != expected_version + 1
        ):
            return False

        result = await self._client.eval(
            _CAS_CHANNEL,
            1,
            self._record_key(channel_id),
            str(expected_version),
            json.dumps(next_record),
        )
        if result == 1:
            await self._client.sadd(self._index_key, channel_id)
        return bool(result == 1)

    async def list(self) -> list[dict[str, Any]]:
        members: Any = await self._client.smembers(self._index_key)
        ids: list[str] = [
            m.decode() if isinstance(m, bytes) else str(m) for m in members
        ]
        records: list[dict[str, Any]] = []
        for cid in ids:
            rec = await self.get(cid)
            if rec is not None:
                records.append(rec)
        return records
