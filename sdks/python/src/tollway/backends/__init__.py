"""Storage backends for Tollway settlement cache and channel state.

Protocols
---------
``SettlementCache``
    Short-lived idempotency store keyed by ``<model>:<nonce>``.  Mirrors
    the interface in packages/server/src/cache.ts.

``ChannelStore``
    Durable channel-state store with compare-and-set writes.  Mirrors the
    interface in packages/server/src/channel-store.ts.

If the gate (#417) or channels (#415) modules are added later, their
definitions must match these protocols exactly.  The protocols here are the
canonical Python source of truth until those modules land.
"""

from __future__ import annotations

from .postgres_backend import PostgresChannelStore, PostgresSettlementCache
from .redis_backend import RedisChannelStore, RedisSettlementCache

__all__ = [
    "PostgresChannelStore",
    "PostgresSettlementCache",
    "RedisChannelStore",
    "RedisSettlementCache",
]
