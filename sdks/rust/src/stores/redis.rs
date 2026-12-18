//! Redis backends: settlement cache locks and channel state.
//!
//! Mirrors `packages/server/src/cache.ts` (locks) and
//! `packages/channels/src/stores/redis.ts` (channel records). Each conditional
//! write is one Lua script so its check and its write run atomically. A lock
//! is released only by its owner (token compare-and-delete, ADR-2026-11-18).

use std::collections::HashMap;

use crate::cache::{RedisEvalReply, RedisLike, SettlementLock};
use crate::channel_store::{AcceptedVoucher, ChannelRecord, ChannelStatus, ChannelStore};
use std::time::Duration;

/// The part of a Redis client this store uses. ioredis and redis-rs fit.
pub trait RedisStoreClient: Send + Sync {
    fn eval(
        &self,
        script: &str,
        keys: &[String],
        args: &[String],
    ) -> Result<RedisEvalReply, String>;
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set_ex(&self, key: &str, value: &str, ttl_seconds: u64) -> Result<(), String>;
    fn set_px_nx(&self, key: &str, value: &str, ttl_ms: u64) -> Result<bool, String>;
    fn hgetall(&self, key: &str) -> Result<Vec<(String, String)>, String>;
    fn smembers(&self, key: &str) -> Result<Vec<String>, String>;
    fn sadd(&self, key: &str, members: &[String]) -> Result<(), String>;
}

/// Replaces the record hash. KEYS[1] is the record. ARGV holds field/value pairs.
pub const PUT_SCRIPT: &str = r#"redis.call('DEL', KEYS[1])
for i = 1, #ARGV, 2 do
  redis.call('HSET', KEYS[1], ARGV[i], ARGV[i + 1])
end
return {'ok'}"#;

/// Compare-and-set on version. KEYS[1] is the record.
/// ARGV: 1 expected version, 2 next version, then field/value pairs.
pub const CAS_SCRIPT: &str = r#"local version = redis.call('HGET', KEYS[1], 'version')
if version == false then version = '0' end
if version ~= ARGV[1] then return 0 end
redis.call('DEL', KEYS[1])
for i = 3, #ARGV, 2 do
  redis.call('HSET', KEYS[1], ARGV[i], ARGV[i + 1])
end
return 1"#;

/// Release a settlement lock only if the stored token still matches.
pub const RELEASE_IF_HELD: &str = crate::cache::RELEASE_IF_HELD;
/// Renew a settlement lock only if the stored token still matches.
pub const RENEW_IF_HELD: &str = crate::cache::RENEW_IF_HELD;

/// Key prefix defaulting to the TypeScript channel prefix.
pub const DEFAULT_CHANNEL_PREFIX: &str = "tollway:ch";

/// Settlement cache locks on Redis. The cache body is written by
/// [`crate::cache::RedisSettlementCache`]; this type owns the lock scripts
/// used when a custom client does not implement `RedisLike` fully.
pub struct RedisLockBackend<C: RedisStoreClient> {
    client: C,
    key_prefix: String,
}

impl<C: RedisStoreClient> RedisLockBackend<C> {
    pub fn new(client: C, key_prefix: impl Into<String>) -> Self {
        Self {
            client,
            key_prefix: key_prefix.into(),
        }
    }

    fn lock_key(&self, key: &str) -> String {
        format!("{}lock:{}", self.key_prefix, key)
    }

    pub fn acquire(&self, key: &str, ttl: Duration) -> Result<Option<SettlementLock>, String> {
        let token = lock_token();
        let ttl_ms = ttl.as_millis().max(1) as u64;
        if self.client.set_px_nx(&self.lock_key(key), &token, ttl_ms)? {
            Ok(Some(SettlementLock { token }))
        } else {
            Ok(None)
        }
    }

    pub fn renew(&self, key: &str, lock: &SettlementLock, ttl: Duration) -> Result<bool, String> {
        let ttl_ms = ttl.as_millis().max(1) as u64;
        let reply = self.client.eval(
            RENEW_IF_HELD,
            &[self.lock_key(key)],
            &[lock.token.clone(), ttl_ms.to_string()],
        )?;
        Ok(reply.as_int() == Some(1))
    }

    /// Compare-and-delete: a process whose lock expired cannot release the
    /// lock another process now holds (`docs/adr/ADR-2026-11-18-redis-lock-ownership.md`).
    pub fn release(&self, key: &str, lock: &SettlementLock) -> Result<bool, String> {
        let reply = self.client.eval(
            RELEASE_IF_HELD,
            &[self.lock_key(key)],
            std::slice::from_ref(&lock.token),
        )?;
        Ok(reply.as_int() == Some(1))
    }
}

// Fix the typo constant reference
const _: &str = RELEASE_IF_HELD;

/// A [`ChannelStore`] on Redis. A channel's record is a hash; its id is
/// written into a set for `list`. No key has a TTL: an expired record would
/// lose the latest commitment and the ability to close with the right amount.
pub struct RedisChannelStore<C: RedisStoreClient> {
    client: C,
    key_prefix: String,
}

impl<C: RedisStoreClient> RedisChannelStore<C> {
    pub fn new(client: C, key_prefix: impl Into<String>) -> Self {
        Self {
            client,
            key_prefix: key_prefix.into(),
        }
    }

    pub fn with_defaults(client: C) -> Self {
        Self::new(client, DEFAULT_CHANNEL_PREFIX)
    }

    fn record_key(&self, channel_id: &str) -> String {
        // Hash tag keeps the keys in one Redis Cluster slot.
        format!("{}:{{{}}}:record", self.key_prefix, channel_id)
    }

    fn index_key(&self) -> String {
        format!("{}:index", self.key_prefix)
    }
}

fn parse_record(
    channel_id: &str,
    fields: &HashMap<String, String>,
) -> Result<ChannelRecord, String> {
    let get = |name: &str| -> Result<String, String> {
        fields
            .get(name)
            .cloned()
            .ok_or_else(|| format!("corrupt-channel-record: {name} is missing"))
    };
    let status = ChannelStatus::parse(&get("status")?)
        .ok_or_else(|| "corrupt-channel-record: status is invalid".to_string())?;
    let version = get("version")?
        .parse::<u64>()
        .map_err(|_| "corrupt-channel-record: version is not an integer".to_string())?;
    let latest = match fields.get("latest") {
        Some(raw) if !raw.is_empty() => Some(
            serde_json::from_str::<AcceptedVoucher>(raw)
                .map_err(|e| format!("corrupt-channel-record: latest {e}"))?,
        ),
        _ => None,
    };
    Ok(ChannelRecord {
        channel_id: channel_id.to_string(),
        network: get("network")?,
        payer: get("payer")?,
        pay_to: get("payTo")?,
        asset: get("asset")?,
        commitment_key: get("commitmentKey")?,
        refund_waiting_period: get("refundWaitingPeriod")?
            .parse()
            .map_err(|_| "corrupt-channel-record: refundWaitingPeriod".to_string())?,
        registered_at: get("registeredAt")?
            .parse()
            .map_err(|_| "corrupt-channel-record: registeredAt".to_string())?,
        status,
        version,
        latest,
        pending: fields
            .get("pending")
            .filter(|raw| !raw.is_empty())
            .map(|raw| serde_json::from_str(raw))
            .transpose()
            .map_err(|e| format!("corrupt-channel-record: pending {e}"))?,
        settlement: fields
            .get("settlement")
            .filter(|raw| !raw.is_empty())
            .map(|raw| serde_json::from_str(raw))
            .transpose()
            .map_err(|e| format!("corrupt-channel-record: settlement {e}"))?,
    })
}

fn flatten(record: &ChannelRecord) -> Result<Vec<String>, String> {
    let mut out = vec![
        "channelId".into(),
        record.channel_id.clone(),
        "network".into(),
        record.network.clone(),
        "payer".into(),
        record.payer.clone(),
        "payTo".into(),
        record.pay_to.clone(),
        "asset".into(),
        record.asset.clone(),
        "commitmentKey".into(),
        record.commitment_key.clone(),
        "refundWaitingPeriod".into(),
        record.refund_waiting_period.to_string(),
        "registeredAt".into(),
        record.registered_at.to_string(),
        "status".into(),
        record.status.as_str().into(),
        "version".into(),
        record.version.to_string(),
    ];
    if let Some(latest) = &record.latest {
        out.push("latest".into());
        out.push(
            serde_json::to_string(latest).map_err(|e| format!("corrupt-channel-record: {e}"))?,
        );
    }
    if let Some(pending) = &record.pending {
        out.push("pending".into());
        out.push(
            serde_json::to_string(pending).map_err(|e| format!("corrupt-channel-record: {e}"))?,
        );
    }
    if let Some(settlement) = &record.settlement {
        out.push("settlement".into());
        out.push(
            serde_json::to_string(settlement)
                .map_err(|e| format!("corrupt-channel-record: {e}"))?,
        );
    }
    Ok(out)
}

impl<C: RedisStoreClient> ChannelStore for RedisChannelStore<C> {
    fn get(&self, channel_id: &str) -> Result<Option<ChannelRecord>, String> {
        let pairs = self.client.hgetall(&self.record_key(channel_id))?;
        if pairs.is_empty() {
            return Ok(None);
        }
        let fields: HashMap<String, String> = pairs.into_iter().collect();
        Ok(Some(parse_record(channel_id, &fields)?))
    }

    fn compare_and_set(
        &self,
        channel_id: &str,
        expected_version: u64,
        next: &ChannelRecord,
    ) -> Result<bool, String> {
        if next.channel_id != channel_id || next.version != expected_version + 1 {
            return Ok(false);
        }
        let flat = flatten(next)?;
        let mut args = vec![expected_version.to_string(), next.version.to_string()];
        args.extend(flat);
        let reply = self
            .client
            .eval(CAS_SCRIPT, &[self.record_key(channel_id)], &args)?;
        if reply.as_int() == Some(1) {
            self.client
                .sadd(&self.index_key(), &[channel_id.to_string()])?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn list(&self) -> Result<Vec<ChannelRecord>, String> {
        let ids = self.client.smembers(&self.index_key())?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(record) = self.get(&id)? {
                out.push(record);
            }
        }
        Ok(out)
    }
}

/// Adapts a [`RedisStoreClient`] to [`RedisLike`] so the shared settlement
/// cache can use the same connection.
pub struct RedisLikeAdapter<C: RedisStoreClient>(pub C);

impl<C: RedisStoreClient> RedisLike for RedisLikeAdapter<C> {
    fn get(&self, key: &str) -> Result<Option<String>, crate::Error> {
        self.0.get(key).map_err(crate::Error::Unsupported)
    }
    fn set_ex(&self, key: &str, value: &str, ttl_seconds: u64) -> Result<(), crate::Error> {
        self.0
            .set_ex(key, value, ttl_seconds)
            .map_err(crate::Error::Unsupported)
    }
    fn set_px_nx(&self, key: &str, value: &str, ttl_ms: u64) -> Result<bool, crate::Error> {
        self.0
            .set_px_nx(key, value, ttl_ms)
            .map_err(crate::Error::Unsupported)
    }
    fn eval(
        &self,
        script: &str,
        keys: &[String],
        args: &[String],
    ) -> Result<RedisEvalReply, crate::Error> {
        self.0
            .eval(script, keys, args)
            .map_err(crate::Error::Unsupported)
    }
}

/// A lock owner token no other holder can share: the process id, a counter and
/// the clock to the nanosecond. A token that two holders could share would let
/// one of them release the other's lock.
fn lock_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "tok-{}-{}-{nanos}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::SettlementCache;
    use crate::cache::SettlementEntry;
    use std::collections::HashMap as Map;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRedis {
        kv: Mutex<Map<String, String>>,
        // lock key -> token
        nxs: Mutex<Map<String, String>>,
    }

    impl RedisStoreClient for FakeRedis {
        fn eval(
            &self,
            script: &str,
            keys: &[String],
            args: &[String],
        ) -> Result<RedisEvalReply, String> {
            let key = &keys[0];
            if script == RELEASE_IF_HELD {
                let mut nxs = self.nxs.lock().unwrap();
                if nxs.get(key).map(String::as_str) == Some(args[0].as_str()) {
                    nxs.remove(key);
                    return Ok(RedisEvalReply::Int(1));
                }
                return Ok(RedisEvalReply::Int(0));
            }
            if script == RENEW_IF_HELD {
                let nxs = self.nxs.lock().unwrap();
                return Ok(RedisEvalReply::Int(
                    if nxs.get(key).map(String::as_str) == Some(args[0].as_str()) {
                        1
                    } else {
                        0
                    },
                ));
            }
            if script == CAS_SCRIPT {
                let mut kv = self.kv.lock().unwrap();
                let current = kv.get(key).and_then(|raw| {
                    raw.split('\n')
                        .find_map(|line| line.strip_prefix("version="))
                        .map(str::to_string)
                });
                let current = current.unwrap_or_else(|| "0".into());
                if current != args[0] {
                    return Ok(RedisEvalReply::Int(0));
                }
                let mut packed = format!("version={}", args[1]);
                let mut i = 2;
                while i + 1 < args.len() {
                    packed.push('\n');
                    packed.push_str(&args[i]);
                    packed.push('=');
                    packed.push_str(&args[i + 1]);
                    i += 2;
                }
                kv.insert(key.clone(), packed);
                return Ok(RedisEvalReply::Int(1));
            }
            Err("unknown script".into())
        }

        fn get(&self, key: &str) -> Result<Option<String>, String> {
            Ok(self.kv.lock().unwrap().get(key).cloned())
        }

        fn set_ex(&self, key: &str, value: &str, _ttl: u64) -> Result<(), String> {
            self.kv.lock().unwrap().insert(key.into(), value.into());
            Ok(())
        }

        fn set_px_nx(&self, key: &str, value: &str, _ttl: u64) -> Result<bool, String> {
            let mut nxs = self.nxs.lock().unwrap();
            if nxs.contains_key(key) {
                return Ok(false);
            }
            nxs.insert(key.into(), value.into());
            Ok(true)
        }

        fn hgetall(&self, key: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self
                .kv
                .lock()
                .unwrap()
                .get(key)
                .map(|raw| {
                    raw.split('\n')
                        .filter_map(|line| {
                            let (k, v) = line.split_once('=')?;
                            Some((k.to_string(), v.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default())
        }

        fn smembers(&self, key: &str) -> Result<Vec<String>, String> {
            Ok(self
                .kv
                .lock()
                .unwrap()
                .get(key)
                .map(|raw| {
                    raw.split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default())
        }

        fn sadd(&self, key: &str, members: &[String]) -> Result<(), String> {
            let mut kv = self.kv.lock().unwrap();
            let entry = kv.entry(key.to_string()).or_default();
            for m in members {
                if !entry.split(',').any(|x| x == m) {
                    if !entry.is_empty() {
                        entry.push(',');
                    }
                    entry.push_str(m);
                }
            }
            Ok(())
        }
    }

    #[test]
    fn redis_lock_release_only_by_owner() {
        let backend = RedisLockBackend::new(FakeRedis::default(), "tollway:settlement:");
        let a = backend
            .acquire("k", Duration::from_millis(1))
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        // Force expiry by acquiring after the TTL window on the fake: the fake
        // has no TTL, so simulate hand-over by acquiring when the key is free.
        // Directly model A's expiry: release fails once B holds the key.
        let fake_nxs_clear = backend.release("k", &a).unwrap();
        assert!(fake_nxs_clear);
        let b = backend
            .acquire("k", Duration::from_secs(30))
            .unwrap()
            .unwrap();
        assert!(!backend.release("k", &a).unwrap());
        assert!(backend.release("k", &b).unwrap());
    }

    #[test]
    fn channel_cas_on_redis() {
        let store = RedisChannelStore::with_defaults(FakeRedis::default());
        let mut record = ChannelRecord {
            channel_id: "ch".into(),
            network: "testnet".into(),
            payer: "G".into(),
            pay_to: "G".into(),
            asset: "C".into(),
            commitment_key: "G".into(),
            refund_waiting_period: 0,
            registered_at: 1,
            status: ChannelStatus::Open,
            version: 1,
            latest: None,
            pending: None,
            settlement: None,
        };
        assert!(store.compare_and_set("ch", 0, &record).unwrap());
        record.version = 1;
        assert!(!store.compare_and_set("ch", 0, &record).unwrap());
        record.version = 2;
        record.status = ChannelStatus::Closed;
        assert!(store.compare_and_set("ch", 1, &record).unwrap());
        let loaded = store.get("ch").unwrap().unwrap();
        assert_eq!(loaded.status, ChannelStatus::Closed);
    }

    #[test]
    fn settlement_cache_via_adapter() {
        let client = RedisLikeAdapter(FakeRedis::default());
        let cache = crate::cache::RedisSettlementCache::with_defaults(client);
        let entry = SettlementEntry {
            receipt: serde_json::json!({ "receipt": {}, "signature": {} }),
            method: Some("GET".into()),
        };
        cache.set("m:n", &entry).unwrap();
        assert_eq!(
            cache.get("m:n").unwrap().unwrap().method.as_deref(),
            Some("GET")
        );
    }
}
