"""Unit tests for Redis and Postgres backends (mock connections)."""

from __future__ import annotations

import asyncio
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

from tollway.backends.postgres_backend import (
    PostgresChannelStore,
    PostgresSettlementCache,
)
from tollway.backends.redis_backend import RedisChannelStore, RedisSettlementCache

# ---------------------------------------------------------------------------
# Helpers to build simple mock clients
# ---------------------------------------------------------------------------


def _make_redis_client() -> MagicMock:
    """Return a mock that satisfies RedisLikeClient."""
    client = MagicMock()
    client.get = AsyncMock(return_value=None)
    client.set = AsyncMock(return_value=None)
    client.delete = AsyncMock(return_value=1)
    client.eval = AsyncMock(return_value=1)
    client.smembers = AsyncMock(return_value=set())
    client.sadd = AsyncMock(return_value=1)
    return client


def _make_pg_conn(fetchone_value: Any = None, rowcount: int = 1) -> MagicMock:
    """Return a mock psycopg3-like async connection."""
    cur = MagicMock()
    cur.fetchone = AsyncMock(return_value=fetchone_value)
    cur.fetchall = AsyncMock(return_value=[])
    cur.rowcount = rowcount
    conn = MagicMock()
    conn.execute = AsyncMock(return_value=cur)
    conn.commit = AsyncMock()
    conn.rollback = AsyncMock()
    return conn


def run(coro: Any) -> Any:
    return asyncio.get_event_loop().run_until_complete(coro)


# ===========================================================================
# Redis settlement cache
# ===========================================================================


class TestRedisSettlementCache:
    def test_get_miss_returns_none(self) -> None:
        client = _make_redis_client()
        cache = RedisSettlementCache(client)
        result = run(cache.get("missing"))
        assert result is None
        client.get.assert_awaited_once_with("tollway:settlement:missing")

    def test_get_hit_deserialises_json(self) -> None:
        entry = {"receipt": {"amount": "100"}, "method": "GET"}
        client = _make_redis_client()
        client.get = AsyncMock(return_value=json.dumps(entry).encode())
        cache = RedisSettlementCache(client)
        result = run(cache.get("k1"))
        assert result == entry

    def test_get_corrupt_returns_none(self) -> None:
        client = _make_redis_client()
        client.get = AsyncMock(return_value=b"not-json")
        cache = RedisSettlementCache(client)
        assert run(cache.get("k1")) is None

    def test_set_uses_ex_ttl(self) -> None:
        client = _make_redis_client()
        cache = RedisSettlementCache(client, ttl_ms=5000)
        entry = {"receipt": {}, "method": "POST"}
        run(cache.set("k2", entry))
        client.set.assert_awaited_once()
        call_kwargs = client.set.call_args[1]
        assert call_kwargs.get("ex") == 5

    def test_set_many_calls_eval(self) -> None:
        client = _make_redis_client()
        cache = RedisSettlementCache(client)
        run(cache.set_many(["k1", "k2"], {"receipt": {}, "method": "GET"}))
        client.eval.assert_awaited_once()
        args = client.eval.call_args[0]
        # numkeys argument
        assert args[1] == 2

    def test_set_many_empty_is_noop(self) -> None:
        client = _make_redis_client()
        cache = RedisSettlementCache(client)
        run(cache.set_many([], {"receipt": {}, "method": "GET"}))
        client.eval.assert_not_awaited()

    def test_acquire_returns_token_on_success(self) -> None:
        client = _make_redis_client()
        client.set = AsyncMock(return_value="OK")
        cache = RedisSettlementCache(client)
        result = run(cache.acquire("lock-key", 5000))
        assert isinstance(result, dict)
        assert "token" in result

    def test_acquire_returns_false_when_taken(self) -> None:
        client = _make_redis_client()
        client.set = AsyncMock(return_value=None)
        cache = RedisSettlementCache(client)
        result = run(cache.acquire("lock-key", 5000))
        assert result is False

    def test_renew_returns_true_on_success(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=1)
        cache = RedisSettlementCache(client)
        assert run(cache.renew("key", {"token": "tok"}, 5000)) is True

    def test_renew_returns_false_when_not_held(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=0)
        cache = RedisSettlementCache(client)
        assert run(cache.renew("key", {"token": "wrong"}, 5000)) is False

    def test_release_returns_true_on_success(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=1)
        cache = RedisSettlementCache(client)
        assert run(cache.release("key", {"token": "tok"})) is True

    def test_release_returns_false_when_not_held(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=0)
        cache = RedisSettlementCache(client)
        assert run(cache.release("key", {"token": "expired"})) is False


# ===========================================================================
# Redis channel store
# ===========================================================================


class TestRedisChannelStore:
    def _record(self, channel_id: str, version: int) -> dict[str, Any]:
        return {
            "channelId": channel_id,
            "version": version,
            "status": "open",
            "payer": "GPAY",
        }

    def test_get_miss_returns_none(self) -> None:
        client = _make_redis_client()
        store = RedisChannelStore(client)
        assert run(store.get("ch1")) is None

    def test_get_hit_returns_dict(self) -> None:
        rec = self._record("ch1", 1)
        client = _make_redis_client()
        client.get = AsyncMock(return_value=json.dumps(rec).encode())
        store = RedisChannelStore(client)
        assert run(store.get("ch1")) == rec

    def test_cas_wrong_channel_id_returns_false(self) -> None:
        client = _make_redis_client()
        store = RedisChannelStore(client)
        rec = self._record("ch2", 1)
        assert run(store.compare_and_set("ch1", 0, rec)) is False

    def test_cas_wrong_version_returns_false(self) -> None:
        client = _make_redis_client()
        store = RedisChannelStore(client)
        rec = self._record("ch1", 5)
        assert run(store.compare_and_set("ch1", 0, rec)) is False

    def test_cas_calls_eval_on_valid_input(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=1)
        store = RedisChannelStore(client)
        rec = self._record("ch1", 1)
        result = run(store.compare_and_set("ch1", 0, rec))
        assert result is True
        client.eval.assert_awaited_once()

    def test_cas_returns_false_when_script_says_zero(self) -> None:
        client = _make_redis_client()
        client.eval = AsyncMock(return_value=0)
        store = RedisChannelStore(client)
        rec = self._record("ch1", 1)
        assert run(store.compare_and_set("ch1", 0, rec)) is False

    def test_list_returns_non_empty_records(self) -> None:
        rec = self._record("ch1", 1)
        client = _make_redis_client()
        client.smembers = AsyncMock(return_value={b"ch1"})
        client.get = AsyncMock(return_value=json.dumps(rec).encode())
        store = RedisChannelStore(client)
        records = run(store.list())
        assert records == [rec]

    def test_list_skips_missing_records(self) -> None:
        client = _make_redis_client()
        client.smembers = AsyncMock(return_value={b"ghost"})
        client.get = AsyncMock(return_value=None)
        store = RedisChannelStore(client)
        assert run(store.list()) == []


# ===========================================================================
# Postgres settlement cache
# ===========================================================================


class TestPostgresSettlementCache:
    def test_get_miss_returns_none(self) -> None:
        conn = _make_pg_conn(fetchone_value=None)
        cache = PostgresSettlementCache(conn)
        assert run(cache.get("k1")) is None

    def test_get_hit_returns_dict(self) -> None:
        entry = {"receipt": {"amount": "50"}, "method": "GET"}
        conn = _make_pg_conn(fetchone_value=(json.dumps(entry),))
        cache = PostgresSettlementCache(conn)
        assert run(cache.get("k1")) == entry

    def test_get_hit_returns_dict_object(self) -> None:
        entry = {"receipt": {"amount": "50"}, "method": "GET"}
        conn = _make_pg_conn(fetchone_value=(entry,))
        cache = PostgresSettlementCache(conn)
        assert run(cache.get("k1")) == entry

    def test_set_executes_upsert(self) -> None:
        conn = _make_pg_conn()
        cache = PostgresSettlementCache(conn)
        run(cache.set("k1", {"receipt": {}, "method": "POST"}))
        conn.execute.assert_awaited()
        conn.commit.assert_awaited_once()

    def test_set_many_calls_execute_per_key(self) -> None:
        conn = _make_pg_conn()
        cache = PostgresSettlementCache(conn)
        run(cache.set_many(["k1", "k2"], {"receipt": {}, "method": "DELETE"}))
        assert conn.execute.await_count == 2
        conn.commit.assert_awaited_once()

    def test_delete_executes_delete(self) -> None:
        conn = _make_pg_conn()
        cache = PostgresSettlementCache(conn)
        run(cache.delete("k1"))
        conn.execute.assert_awaited_once()
        conn.commit.assert_awaited_once()


# ===========================================================================
# Postgres channel store
# ===========================================================================


class TestPostgresChannelStore:
    def _record(self, channel_id: str, version: int) -> dict[str, Any]:
        return {"channelId": channel_id, "version": version, "status": "open"}

    def test_get_miss_returns_none(self) -> None:
        conn = _make_pg_conn(fetchone_value=None)
        store = PostgresChannelStore(conn)
        assert run(store.get("ch1")) is None

    def test_get_hit_returns_dict(self) -> None:
        rec = self._record("ch1", 1)
        conn = _make_pg_conn(fetchone_value=(json.dumps(rec),))
        store = PostgresChannelStore(conn)
        assert run(store.get("ch1")) == rec

    def test_cas_wrong_channel_id_returns_false(self) -> None:
        conn = _make_pg_conn(rowcount=0)
        store = PostgresChannelStore(conn)
        rec = self._record("other", 1)
        assert run(store.compare_and_set("ch1", 0, rec)) is False

    def test_cas_wrong_version_mismatch_returns_false(self) -> None:
        conn = _make_pg_conn(rowcount=0)
        store = PostgresChannelStore(conn)
        # expected_version 0 but next has version 5
        rec = self._record("ch1", 5)
        assert run(store.compare_and_set("ch1", 0, rec)) is False

    def test_cas_first_write_uses_insert(self) -> None:
        conn = _make_pg_conn(rowcount=1)
        store = PostgresChannelStore(conn)
        rec = self._record("ch1", 1)
        result = run(store.compare_and_set("ch1", 0, rec))
        assert result is True
        sql: str = conn.execute.call_args[0][0]
        assert "INSERT" in sql

    def test_cas_update_uses_version_where(self) -> None:
        conn = _make_pg_conn(rowcount=1)
        store = PostgresChannelStore(conn)
        rec = self._record("ch1", 3)
        result = run(store.compare_and_set("ch1", 2, rec))
        assert result is True
        sql: str = conn.execute.call_args[0][0]
        assert "UPDATE" in sql

    def test_cas_returns_false_when_no_rows_updated(self) -> None:
        conn = _make_pg_conn(rowcount=0)
        store = PostgresChannelStore(conn)
        rec = self._record("ch1", 3)
        assert run(store.compare_and_set("ch1", 2, rec)) is False

    def test_list_returns_all_records(self) -> None:
        rec1 = self._record("ch1", 1)
        rec2 = self._record("ch2", 2)
        cur = MagicMock()
        cur.fetchall = AsyncMock(
            return_value=[(json.dumps(rec1),), (json.dumps(rec2),)]
        )
        conn = MagicMock()
        conn.execute = AsyncMock(return_value=cur)
        conn.commit = AsyncMock()
        store = PostgresChannelStore(conn)
        records = run(store.list())
        assert records == [rec1, rec2]

    def test_list_skips_corrupt_rows(self) -> None:
        cur = MagicMock()
        cur.fetchall = AsyncMock(return_value=[("not-json",)])
        conn = MagicMock()
        conn.execute = AsyncMock(return_value=cur)
        store = PostgresChannelStore(conn)
        assert run(store.list()) == []
