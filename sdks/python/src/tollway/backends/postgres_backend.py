"""PostgreSQL backends for Tollway settlement cache and channel state.

Settlement cache
----------------
``PostgresSettlementCache`` implements the ``SettlementCache`` protocol
(packages/server/src/cache.ts) using psycopg 3.  Entries are written with
an ``expires_at`` timestamp so the database expires them on its own clock.

Channel store
-------------
``PostgresSettlementCache`` and ``PostgresChannelStore`` implement the same
interfaces as the TS ``createRedisSettlementCache`` and
``createInMemoryChannelStore``.

The channel compare-and-set uses ``UPDATE ... WHERE version = expected``
(READ COMMITTED isolation).  A racing UPDATE waits on the row lock and then
re-checks the WHERE clause, so exactly one of two racing writers succeeds.
This is the same design as packages/channels/src/stores/postgres.ts.

Schema
------
Apply the two CREATE TABLE statements below before using these classes::

    CREATE TABLE tollway_settlement_cache (
        key        TEXT PRIMARY KEY,
        entry      JSONB NOT NULL,
        expires_at TIMESTAMPTZ NOT NULL
    );

    CREATE TABLE tollway_channel_records (
        channel_id TEXT PRIMARY KEY,
        record     JSONB NOT NULL,
        version    INTEGER NOT NULL
    );

Client injection
----------------
Both classes accept any object whose ``execute`` / ``fetchone`` / ``fetchall``
methods match psycopg 3's ``AsyncConnection`` / ``AsyncCursor`` signature.
Tests inject a lightweight mock.
"""

from __future__ import annotations

import json
from typing import Any, Protocol, runtime_checkable

# ---------------------------------------------------------------------------
# Protocols (structural -- psycopg 3 AsyncConnection / AsyncCursor satisfy these)
# ---------------------------------------------------------------------------


@runtime_checkable
class AsyncCursorLike(Protocol):
    async def execute(self, query: str, params: Any = None) -> Any: ...
    async def fetchone(self) -> Any: ...
    async def fetchall(self) -> Any: ...


@runtime_checkable
class AsyncConnectionLike(Protocol):
    async def execute(self, query: str, params: Any = None) -> AsyncCursorLike: ...
    async def commit(self) -> None: ...
    async def rollback(self) -> None: ...


# ---------------------------------------------------------------------------
# Settlement cache
# ---------------------------------------------------------------------------

_SETTLEMENT_TABLE = "tollway_settlement_cache"


class PostgresSettlementCache:
    """PostgreSQL-backed settlement idempotency cache.

    Parameters
    ----------
    conn:
        An open psycopg 3 ``AsyncConnection`` (or compatible mock).
    table:
        Table name.  Defaults to ``tollway_settlement_cache``.
    """

    def __init__(
        self,
        conn: AsyncConnectionLike,
        *,
        table: str = _SETTLEMENT_TABLE,
        ttl_ms: int = 30_000,
    ) -> None:
        self._conn = conn
        self._table = table
        self._ttl_ms = ttl_ms

    async def get(self, key: str) -> dict[str, Any] | None:
        cur = await self._conn.execute(
            f"SELECT entry FROM {self._table}"
            " WHERE key = %s AND expires_at > NOW()",
            (key,),
        )
        row = await cur.fetchone()
        if row is None:
            return None
        raw = row[0]
        if isinstance(raw, str):
            try:
                return json.loads(raw)  # type: ignore[no-any-return]
            except (json.JSONDecodeError, ValueError):
                return None
        # psycopg 3 returns JSONB as a dict already
        return raw  # type: ignore[return-value]

    async def set(self, key: str, entry: dict[str, Any]) -> None:
        await self._conn.execute(
            f"INSERT INTO {self._table} (key, entry, expires_at)"
            " VALUES (%s, %s::jsonb,"
            " NOW() + make_interval(secs => %s))"
            " ON CONFLICT (key) DO UPDATE"
            " SET entry = EXCLUDED.entry, expires_at = EXCLUDED.expires_at",
            (key, json.dumps(entry), self._ttl_ms / 1000.0),
        )
        await self._conn.commit()

    async def set_many(
        self, keys: list[str], entry: dict[str, Any]
    ) -> None:
        """Write *entry* under every key with the same expiry."""
        for key in keys:
            await self._conn.execute(
                f"INSERT INTO {self._table} (key, entry, expires_at)"
                " VALUES (%s, %s::jsonb,"
                " NOW() + make_interval(secs => %s))"
                " ON CONFLICT (key) DO UPDATE"
                " SET entry = EXCLUDED.entry, expires_at = EXCLUDED.expires_at",
                (key, json.dumps(entry), self._ttl_ms / 1000.0),
            )
        await self._conn.commit()

    async def delete(self, key: str) -> None:
        await self._conn.execute(
            f"DELETE FROM {self._table} WHERE key = %s",
            (key,),
        )
        await self._conn.commit()


# ---------------------------------------------------------------------------
# Channel store
# ---------------------------------------------------------------------------

_CHANNEL_TABLE = "tollway_channel_records"


class PostgresChannelStore:
    """PostgreSQL-backed channel state store.

    Uses ``UPDATE ... WHERE version = expected_version`` for compare-and-set.
    With READ COMMITTED isolation a racing update waits on the row lock,
    re-checks, and fails, so exactly one writer advances the channel.

    Parameters
    ----------
    conn:
        An open psycopg 3 ``AsyncConnection`` (or compatible mock).
    table:
        Table name.  Defaults to ``tollway_channel_records``.
    """

    def __init__(
        self,
        conn: AsyncConnectionLike,
        *,
        table: str = _CHANNEL_TABLE,
    ) -> None:
        self._conn = conn
        self._table = table

    async def get(self, channel_id: str) -> dict[str, Any] | None:
        cur = await self._conn.execute(
            f"SELECT record FROM {self._table} WHERE channel_id = %s",
            (channel_id,),
        )
        row = await cur.fetchone()
        if row is None:
            return None
        raw = row[0]
        if isinstance(raw, str):
            try:
                return json.loads(raw)  # type: ignore[no-any-return]
            except (json.JSONDecodeError, ValueError):
                return None
        return raw  # type: ignore[return-value]

    async def compare_and_set(
        self,
        channel_id: str,
        expected_version: int,
        next_record: dict[str, Any],
    ) -> bool:
        """Write *next_record* only when the stored version equals *expected_version*.

        Returns True when the write landed, False otherwise.
        """
        if (
            next_record.get("channelId") != channel_id
            or next_record.get("version") != expected_version + 1
        ):
            return False

        new_version = expected_version + 1

        if expected_version == 0:
            # First write: INSERT ... ON CONFLICT DO NOTHING, then check rowcount.
            cur = await self._conn.execute(
                f"INSERT INTO {self._table} (channel_id, record, version)"
                " VALUES (%s, %s::jsonb, %s)"
                " ON CONFLICT (channel_id) DO NOTHING",
                (channel_id, json.dumps(next_record), new_version),
            )
            # psycopg 3: rowcount is on the cursor
            affected: int = getattr(cur, "rowcount", -1)
            await self._conn.commit()
            return affected == 1

        cur = await self._conn.execute(
            f"UPDATE {self._table}"
            " SET record = %s::jsonb, version = %s"
            " WHERE channel_id = %s AND version = %s",
            (json.dumps(next_record), new_version, channel_id, expected_version),
        )
        affected = getattr(cur, "rowcount", -1)
        await self._conn.commit()
        return affected == 1

    async def list(self) -> list[dict[str, Any]]:
        cur = await self._conn.execute(
            f"SELECT record FROM {self._table} ORDER BY channel_id"
        )
        rows = await cur.fetchall()
        result: list[dict[str, Any]] = []
        for row in rows:
            raw = row[0]
            if isinstance(raw, str):
                try:
                    result.append(json.loads(raw))
                except (json.JSONDecodeError, ValueError):
                    pass
            else:
                result.append(raw)
        return result
