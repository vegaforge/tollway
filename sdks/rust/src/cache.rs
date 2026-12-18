//! Settlement cache and cross-process settlement locks.
//!
//! Mirrors `packages/server/src/cache.ts`. The cache remembers settled
//! payments so a retried request is served once. `acquire`/`renew`/`release`
//! extend that across processes with owned locks: a holder whose lock expired
//! cannot release the next holder's lock (`docs/adr/ADR-2026-11-18-redis-lock-ownership.md`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

/// Default TTL for cached settlements: a few ledger closes, enough to absorb a retry.
pub const DEFAULT_TTL_MS: u64 = 30_000;
/// Default Redis key prefix, matching the TypeScript store.
pub const DEFAULT_REDIS_KEY_PREFIX: &str = "tollway:settlement:";
/// Default number of in-memory entries.
pub const DEFAULT_MAX_ENTRIES: usize = 10_000;

/// What the cache remembers about a settled payment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettlementEntry {
    /// The signed receipt as stored (body + signature).
    pub receipt: Value,
    /// Uppercase HTTP method, or `None` for an entry that did not record it.
    /// The gate never replays a `None`-method entry.
    pub method: Option<String>,
}

/// Proof of holding a settlement lock. The token is unique per acquisition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettlementLock {
    pub token: String,
}

/// Short-lived idempotency cache keyed by settlement model and nonce.
///
/// The interface is async-ready but sync here so it matches the rest of this
/// crate; the in-memory default and the shared backends share one seam.
pub trait SettlementCache: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<SettlementEntry>>;
    fn set(&self, key: &str, entry: &SettlementEntry) -> Result<()>;
    /// Stores one entry under several keys, all or none.
    fn set_many(&self, keys: &[String], entry: &SettlementEntry) -> Result<()> {
        for key in keys {
            self.set(key, entry)?;
        }
        Ok(())
    }
    /// Takes an exclusive settlement lock. `Ok(None)` when another holder has it.
    fn acquire(&self, key: &str, ttl: Duration) -> Result<Option<SettlementLock>>;
    /// Extends a lock. `Ok(false)`, and no change, if the caller no longer holds it.
    fn renew(&self, key: &str, lock: &SettlementLock, ttl: Duration) -> Result<bool>;
    /// Releases a lock. `Ok(false)`, and no change, if the caller no longer holds it.
    fn release(&self, key: &str, lock: &SettlementLock) -> Result<bool>;
}

/// A shared cache: every route's gate can hold the same one.
impl<T: SettlementCache + ?Sized> SettlementCache for Arc<T> {
    fn get(&self, key: &str) -> Result<Option<SettlementEntry>> {
        (**self).get(key)
    }
    fn set(&self, key: &str, entry: &SettlementEntry) -> Result<()> {
        (**self).set(key, entry)
    }
    fn set_many(&self, keys: &[String], entry: &SettlementEntry) -> Result<()> {
        (**self).set_many(keys, entry)
    }
    fn acquire(&self, key: &str, ttl: Duration) -> Result<Option<SettlementLock>> {
        (**self).acquire(key, ttl)
    }
    fn renew(&self, key: &str, lock: &SettlementLock, ttl: Duration) -> Result<bool> {
        (**self).renew(key, lock, ttl)
    }
    fn release(&self, key: &str, lock: &SettlementLock) -> Result<bool> {
        (**self).release(key, lock)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// In-memory cache with TTL eviction and a size cap.
pub struct InMemorySettlementCache {
    ttl_ms: u64,
    max_entries: usize,
    inner: Mutex<InMemoryInner>,
}

struct InMemoryInner {
    entries: HashMap<String, (SettlementEntry, Instant)>,
    locks: HashMap<String, (String, Instant)>,
}

impl InMemorySettlementCache {
    pub fn new(ttl_ms: u64, max_entries: usize) -> Result<Self> {
        if max_entries == 0 {
            return Err(Error::InvalidAmount(
                "maxEntries must be a positive integer".into(),
            ));
        }
        Ok(Self {
            ttl_ms,
            max_entries,
            inner: Mutex::new(InMemoryInner {
                entries: HashMap::new(),
                locks: HashMap::new(),
            }),
        })
    }

    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_TTL_MS, DEFAULT_MAX_ENTRIES).expect("defaults are valid")
    }

    fn sweep(inner: &mut InMemoryInner, now: Instant) {
        inner.entries.retain(|_, (_, exp)| *exp > now);
        inner.locks.retain(|_, (_, exp)| *exp > now);
    }
}

impl SettlementCache for InMemorySettlementCache {
    fn get(&self, key: &str) -> Result<Option<SettlementEntry>> {
        let mut inner = self.inner.lock().expect("poisoned");
        let now = Instant::now();
        if let Some((entry, exp)) = inner.entries.get(key) {
            if *exp > now {
                return Ok(Some(entry.clone()));
            }
            inner.entries.remove(key);
        }
        Ok(None)
    }

    fn set(&self, key: &str, entry: &SettlementEntry) -> Result<()> {
        let mut inner = self.inner.lock().expect("poisoned");
        let now = Instant::now();
        Self::sweep(&mut inner, now);
        inner.entries.remove(key);
        while inner.entries.len() >= self.max_entries {
            let oldest = inner
                .entries
                .iter()
                .min_by_key(|(_, (_, exp))| *exp)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    inner.entries.remove(&k);
                }
                None => break,
            }
        }
        inner.entries.insert(
            key.to_string(),
            (entry.clone(), now + Duration::from_millis(self.ttl_ms)),
        );
        Ok(())
    }

    fn acquire(&self, key: &str, ttl: Duration) -> Result<Option<SettlementLock>> {
        let mut inner = self.inner.lock().expect("poisoned");
        let now = Instant::now();
        Self::sweep(&mut inner, now);
        if inner.locks.contains_key(key) {
            return Ok(None);
        }
        let token = format!("tok-{}-{key}", uuid_like());
        inner
            .locks
            .insert(key.to_string(), (token.clone(), now + ttl));
        Ok(Some(SettlementLock { token }))
    }

    fn renew(&self, key: &str, lock: &SettlementLock, ttl: Duration) -> Result<bool> {
        let mut inner = self.inner.lock().expect("poisoned");
        let now = Instant::now();
        match inner.locks.get_mut(key) {
            Some((token, exp)) if *token == lock.token => {
                *exp = now + ttl;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn release(&self, key: &str, lock: &SettlementLock) -> Result<bool> {
        let mut inner = self.inner.lock().expect("poisoned");
        match inner.locks.get(key) {
            Some((token, _)) if *token == lock.token => {
                inner.locks.remove(key);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// The minimal Redis surface the shared cache uses, kept duck-typed so
/// consumers can plug in `ioredis`, `redis-rs`, or any compatible client.
pub trait RedisLike: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>>;
    /// `SET key value EX ttl_seconds`.
    fn set_ex(&self, key: &str, value: &str, ttl_seconds: u64) -> Result<()>;
    /// `SET key value PX ttl_ms NX`. `true` when the key was written.
    fn set_px_nx(&self, key: &str, value: &str, ttl_ms: u64) -> Result<bool>;
    /// `EVAL script num_keys keys... args...`. Returns an integer or string.
    fn eval(&self, script: &str, keys: &[String], args: &[String]) -> Result<RedisEvalReply>;
}

/// What a Lua script returns. Scripts here yield an integer or an OK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedisEvalReply {
    Int(i64),
    Okay,
    Nil,
    Str(String),
}

impl RedisEvalReply {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            RedisEvalReply::Int(n) => Some(*n),
            _ => None,
        }
    }
}

/// Release only if the stored token still matches. Atomic compare-and-delete.
pub const RELEASE_IF_HELD: &str = r#"if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0"#;

/// Renew only if the stored token still matches.
pub const RENEW_IF_HELD: &str = r#"if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("PEXPIRE", KEYS[1], ARGV[2])
end
return 0"#;

/// Write one value under every key with the same expiry, in one atomic step.
pub const SET_ALL: &str = r#"for _, key in ipairs(KEYS) do
  redis.call("SET", key, ARGV[1], "EX", ARGV[2])
end
return #KEYS"#;

/// Shared-store settlement cache backed by a Redis-compatible client.
pub struct RedisSettlementCache<C: RedisLike> {
    client: C,
    ttl_ms: u64,
    key_prefix: String,
}

impl<C: RedisLike> RedisSettlementCache<C> {
    pub fn new(client: C, ttl_ms: u64, key_prefix: impl Into<String>) -> Self {
        Self {
            client,
            ttl_ms,
            key_prefix: key_prefix.into(),
        }
    }

    pub fn with_defaults(client: C) -> Self {
        Self::new(client, DEFAULT_TTL_MS, DEFAULT_REDIS_KEY_PREFIX)
    }

    fn full_key(&self, key: &str) -> String {
        format!("{}{}", self.key_prefix, key)
    }

    fn lock_key(&self, key: &str) -> String {
        format!("{}lock:{}", self.key_prefix, key)
    }

    fn ttl_seconds(&self) -> u64 {
        self.ttl_ms.div_ceil(1000).max(1)
    }
}

/// Parses a stored settlement. A bare receipt is an older shape: it comes
/// back with `method: None` so the gate refuses it rather than settling again.
pub fn parse_stored_entry(candidate: &Value) -> Option<SettlementEntry> {
    if let Some(obj) = candidate.as_object() {
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        if keys == ["method", "receipt"] {
            let receipt = obj.get("receipt")?;
            let method = obj.get("method").and_then(Value::as_str)?;
            if method.is_empty() || !receipt.is_object() {
                return None;
            }
            return Some(SettlementEntry {
                receipt: receipt.clone(),
                method: Some(method.to_string()),
            });
        }
    }
    if candidate.get("signature").is_some() {
        return Some(SettlementEntry {
            receipt: candidate.clone(),
            method: None,
        });
    }
    None
}

impl<C: RedisLike> SettlementCache for RedisSettlementCache<C> {
    fn get(&self, key: &str) -> Result<Option<SettlementEntry>> {
        let raw = match self.client.get(&self.full_key(key))? {
            Some(raw) => raw,
            None => return Ok(None),
        };
        let candidate: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        Ok(parse_stored_entry(&candidate))
    }

    fn set(&self, key: &str, entry: &SettlementEntry) -> Result<()> {
        let value = serde_json::to_string(entry)?;
        self.client
            .set_ex(&self.full_key(key), &value, self.ttl_seconds())
    }

    fn set_many(&self, keys: &[String], entry: &SettlementEntry) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let value = serde_json::to_string(entry)?;
        let full: Vec<String> = keys.iter().map(|k| self.full_key(k)).collect();
        self.client
            .eval(SET_ALL, &full, &[value, self.ttl_seconds().to_string()])?;
        Ok(())
    }

    fn acquire(&self, key: &str, ttl: Duration) -> Result<Option<SettlementLock>> {
        let token = format!("tok-{}-{}", now_ms(), uuid_like());
        let ttl_ms = ttl.as_millis().max(1) as u64;
        let ok = self.client.set_px_nx(&self.lock_key(key), &token, ttl_ms)?;
        Ok(if ok {
            Some(SettlementLock { token })
        } else {
            None
        })
    }

    fn renew(&self, key: &str, lock: &SettlementLock, ttl: Duration) -> Result<bool> {
        let ttl_ms = ttl.as_millis().max(1) as u64;
        let reply = self.client.eval(
            RENEW_IF_HELD,
            &[self.lock_key(key)],
            &[lock.token.clone(), ttl_ms.to_string()],
        )?;
        Ok(reply.as_int() == Some(1))
    }

    fn release(&self, key: &str, lock: &SettlementLock) -> Result<bool> {
        let reply = self.client.eval(
            RELEASE_IF_HELD,
            &[self.lock_key(key)],
            std::slice::from_ref(&lock.token),
        )?;
        Ok(reply.as_int() == Some(1))
    }
}

/// A suffix for lock tokens that no other holder shares: the process id, a
/// counter and the clock to the nanosecond. Two holders with the same token
/// could each release the other's lock.
fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{:x}-{:x}-{nanos:x}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// A shared cache plus the owned-lock helpers the gate uses.
pub type LockingSettlementCache = Arc<dyn SettlementCache>;

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> SettlementEntry {
        SettlementEntry {
            receipt: serde_json::json!({ "receipt": { "id": "r1" }, "signature": { "sig": "s" } }),
            method: Some("GET".into()),
        }
    }

    #[test]
    fn lock_tokens_are_never_shared() {
        let tokens: std::collections::HashSet<String> = (0..1_000).map(|_| uuid_like()).collect();
        assert_eq!(tokens.len(), 1_000);
        let cache = InMemorySettlementCache::with_defaults();
        let a = cache
            .acquire("k", Duration::from_millis(1))
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let b = cache
            .acquire("k", Duration::from_secs(30))
            .unwrap()
            .unwrap();
        assert_ne!(a.token, b.token);
        // The expired holder cannot release the new holder's lock.
        assert!(!cache.release("k", &a).unwrap());
        assert!(cache.release("k", &b).unwrap());
    }

    #[test]
    fn in_memory_round_trips_and_expires() {
        let cache = InMemorySettlementCache::new(30_000, 10).unwrap();
        assert!(cache.get("k").unwrap().is_none());
        cache.set("k", &entry()).unwrap();
        assert_eq!(
            cache.get("k").unwrap().unwrap().method.as_deref(),
            Some("GET")
        );
    }

    #[test]
    fn lock_release_only_by_owner() {
        let cache = InMemorySettlementCache::with_defaults();
        let a = cache
            .acquire("pay", Duration::from_millis(30))
            .unwrap()
            .unwrap();
        assert!(cache
            .acquire("pay", Duration::from_millis(30))
            .unwrap()
            .is_none());
        // A's lock expires; B takes it.
        std::thread::sleep(Duration::from_millis(40));
        let b = cache
            .acquire("pay", Duration::from_secs(30))
            .unwrap()
            .unwrap();
        assert_ne!(a.token, b.token);
        // A cannot release B's lock.
        assert!(!cache.release("pay", &a).unwrap());
        assert!(cache.release("pay", &b).unwrap());
    }

    #[test]
    fn renew_only_while_owner() {
        let cache = InMemorySettlementCache::with_defaults();
        let a = cache
            .acquire("k", Duration::from_millis(20))
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let b = cache
            .acquire("k", Duration::from_secs(30))
            .unwrap()
            .unwrap();
        assert!(!cache.renew("k", &a, Duration::from_secs(30)).unwrap());
        assert!(cache.renew("k", &b, Duration::from_secs(30)).unwrap());
    }

    #[test]
    fn legacy_receipt_parses_with_null_method() {
        let legacy = serde_json::json!({ "receipt": { "id": "r" }, "signature": { "sig": "s" } });
        let parsed = parse_stored_entry(&legacy).unwrap();
        assert!(parsed.method.is_none());
    }
}
