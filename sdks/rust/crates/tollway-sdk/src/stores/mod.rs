//! Shared-store backends for settlement cache locks and channel state.
//!
//! The TypeScript packages inject duck-typed clients (`RedisLikeClient`,
//! `PostgresQueryable`) so they take on no driver dependency. This module
//! does the same: the Lua and SQL are complete and the caller plugs in
//! `redis` / `sqlx` (or any compatible client).

pub mod postgres;
pub mod redis;

pub use postgres::{PostgresChannelStore, PostgresQueryable, PostgresRow};
pub use redis::{RedisChannelStore, RedisStoreClient};
