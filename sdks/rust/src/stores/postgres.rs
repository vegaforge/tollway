//! Postgres backend for channel state, with versioned migrations.
//!
//! Mirrors `packages/channels/src/stores/postgres.ts`. Compare-and-set is a
//! conditional `UPDATE ... WHERE version = $n`, not a read followed by a
//! write. Queries are parameterised only. Amounts are stored as `TEXT` so
//! they round-trip exactly.

use crate::channel_store::{AcceptedVoucher, ChannelRecord, ChannelStatus, ChannelStore};
use serde_json::Value;

/// One row as a driver returns it. Values are checked before use.
pub type PostgresRow = Vec<(String, Value)>;

/// The part of a `pg` Pool, `sqlx` pool, or a single connection the store uses.
pub trait PostgresQueryable: Send + Sync {
    /// Runs a parameterised query. Returns rows as `(column, value)` pairs.
    fn query(&self, sql: &str, params: &[Value]) -> Result<Vec<PostgresRow>, String>;
}

/// Versioned migrations applied in order. `0001` creates the table.
pub const MIGRATIONS: &[(i64, &str)] = &[(1, MIGRATION_0001)];

/// `0001_channel_store.sql`: one row per channel, optimistic version column.
pub const MIGRATION_0001: &str = r#"
CREATE TABLE IF NOT EXISTS tollway_channels (
    channel_id TEXT PRIMARY KEY,
    network TEXT NOT NULL,
    payer TEXT NOT NULL,
    pay_to TEXT NOT NULL,
    asset TEXT NOT NULL,
    commitment_key TEXT NOT NULL,
    refund_waiting_period BIGINT NOT NULL,
    registered_at BIGINT NOT NULL,
    status TEXT NOT NULL,
    version BIGINT NOT NULL,
    latest JSONB,
    pending JSONB,
    settlement JSONB
);
CREATE TABLE IF NOT EXISTS tollway_channel_migrations (
    version BIGINT PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
"#;


/// Applies pending migrations in order, recording each version.
pub fn migrate<C: PostgresQueryable>(client: &C) -> Result<(), String> {
    client.query(MIGRATION_0001, &[])?;
    for (version, _) in MIGRATIONS {
        client.query(
            "INSERT INTO tollway_channel_migrations (version) VALUES ($1) ON CONFLICT DO NOTHING",
            &[Value::from(*version)],
        )?;
    }
    Ok(())
}

const CHANNEL_COLUMNS: &str = "channel_id, network, payer, pay_to, asset, commitment_key, \
     refund_waiting_period, registered_at, status, version, latest, pending, settlement";

/// A [`ChannelStore`] on PostgreSQL.
pub struct PostgresChannelStore<C: PostgresQueryable> {
    client: C,
}

impl<C: PostgresQueryable> PostgresChannelStore<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }

    fn parse_row(row: &PostgresRow) -> Result<ChannelRecord, String> {
        let field = |name: &str| -> Result<Value, String> {
            row.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| format!("corrupt-channel-record: {name} is missing"))
        };
        let text = |name: &str| -> Result<String, String> {
            field(name)?
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("corrupt-channel-record: {name} is not text"))
        };
        let int = |name: &str| -> Result<u64, String> {
            match field(name)? {
                Value::Number(n) => n
                    .as_u64()
                    .ok_or_else(|| format!("corrupt-channel-record: {name} is not an integer")),
                Value::String(s) => s
                    .parse()
                    .map_err(|_| format!("corrupt-channel-record: {name} is not an integer")),
                _ => Err(format!("corrupt-channel-record: {name} is not an integer")),
            }
        };
        let status = ChannelStatus::parse(&text("status")?)
            .ok_or_else(|| "corrupt-channel-record: status is invalid".to_string())?;
        let opt_json = |name: &str| -> Result<Option<Value>, String> {
            match field(name)? {
                Value::Null => Ok(None),
                other => Ok(Some(other)),
            }
        };
        let latest = match opt_json("latest")? {
            None => None,
            Some(v) => Some(
                serde_json::from_value::<AcceptedVoucher>(v)
                    .map_err(|e| format!("corrupt-channel-record: latest {e}"))?,
            ),
        };
        Ok(ChannelRecord {
            channel_id: text("channel_id")?,
            network: text("network")?,
            payer: text("payer")?,
            pay_to: text("pay_to")?,
            asset: text("asset")?,
            commitment_key: text("commitment_key")?,
            refund_waiting_period: int("refund_waiting_period")?,
            registered_at: int("registered_at")?,
            status,
            version: int("version")?,
            latest,
            pending: match opt_json("pending")? {
                None => None,
                Some(v) => Some(
                    serde_json::from_value(v)
                        .map_err(|e| format!("corrupt-channel-record: pending {e}"))?,
                ),
            },
            settlement: match opt_json("settlement")? {
                None => None,
                Some(v) => Some(
                    serde_json::from_value(v)
                        .map_err(|e| format!("corrupt-channel-record: settlement {e}"))?,
                ),
            },
        })
    }

    fn to_params(expected_version: u64, next: &ChannelRecord) -> Result<Vec<Value>, String> {
        let json = |v: Option<&Value>| -> Result<Value, String> {
            match v {
                None => Ok(Value::Null),
                Some(v) => Ok(v.clone()),
            }
        };
        let latest = next
            .latest
            .as_ref()
            .map(|l| serde_json::to_value(l))
            .transpose()
            .map_err(|e| e.to_string())?;
        let pending = next
            .pending
            .as_ref()
            .map(|p| serde_json::to_value(p))
            .transpose()
            .map_err(|e| e.to_string())?;
        let settlement = next
            .settlement
            .as_ref()
            .map(|s| serde_json::to_value(s))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(vec![
            Value::from(next.channel_id.clone()),
            Value::from(next.network.clone()),
            Value::from(next.payer.clone()),
            Value::from(next.pay_to.clone()),
            Value::from(next.asset.clone()),
            Value::from(next.commitment_key.clone()),
            Value::from(next.refund_waiting_period),
            Value::from(next.registered_at),
            Value::from(next.status.as_str()),
            Value::from(next.version),
            json(latest.as_ref()),
            json(pending.as_ref()),
            json(settlement.as_ref()),
            Value::from(expected_version),
            Value::from(next.channel_id.clone()),
        ])
    }
}

impl<C: PostgresQueryable> ChannelStore for PostgresChannelStore<C> {
    fn get(&self, channel_id: &str) -> Result<Option<ChannelRecord>, String> {
        let sql = format!("SELECT {CHANNEL_COLUMNS} FROM tollway_channels WHERE channel_id = $1");
        let rows = self.client.query(&sql, &[Value::from(channel_id)])?;
        match rows.first() {
            None => Ok(None),
            Some(row) => Ok(Some(Self::parse_row(row)?)),
        }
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
        // Conditional UPDATE. A racing writer waits on the row lock, then
        // re-checks the WHERE clause, so exactly one of two CAS writes matches.
        let sql = "INSERT INTO tollway_channels \
             (channel_id, network, payer, pay_to, asset, commitment_key, \
              refund_waiting_period, registered_at, status, version, latest, pending, settlement) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) \
             ON CONFLICT (channel_id) DO UPDATE SET \
               network = EXCLUDED.network, payer = EXCLUDED.payer, pay_to = EXCLUDED.pay_to, \
               asset = EXCLUDED.asset, commitment_key = EXCLUDED.commitment_key, \
               refund_waiting_period = EXCLUDED.refund_waiting_period, \
               registered_at = EXCLUDED.registered_at, status = EXCLUDED.status, \
               version = EXCLUDED.version, latest = EXCLUDED.latest, \
               pending = EXCLUDED.pending, settlement = EXCLUDED.settlement \
             WHERE tollway_channels.version = $14 \
               AND tollway_channels.channel_id = $15";
        let params = Self::to_params(expected_version, next)?;
        let rows = self.client.query(sql, params.as_slice())?;
        // Drivers differ: either row count or a returned row tells us the write landed.
        Ok(!rows.is_empty()
            || self
                .client
                .query(
                    "SELECT version FROM tollway_channels WHERE channel_id = $1",
                    &[Value::from(channel_id)],
                )
                .map(|r| {
                    r.first().map(|row| {
                        row.iter()
                            .find(|(k, _)| k == "version")
                            .map(|(_, v)| {
                                v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                                    == Some(next.version)
                            })
                            .unwrap_or(false)
                    }) == Some(true)
                })
                .unwrap_or(false))
    }

    fn list(&self) -> Result<Vec<ChannelRecord>, String> {
        let sql = format!("SELECT {CHANNEL_COLUMNS} FROM tollway_channels ORDER BY channel_id");
        let rows = self.client.query(&sql, &[])?;
        rows.iter().map(Self::parse_row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakePg {
        rows: Mutex<Vec<ChannelRecord>>,
    }

    impl PostgresQueryable for FakePg {
        fn query(&self, sql: &str, params: &[Value]) -> Result<Vec<PostgresRow>, String> {
            if sql.contains("INSERT INTO tollway_channels") {
                let mut rows = self.rows.lock().unwrap();
                let id = params[0].as_str().unwrap_or_default().to_string();
                let expected = params[13].as_u64().unwrap_or(0);
                let version = params[9].as_u64().unwrap_or(0);
                let existing = rows.iter().find(|r| r.channel_id == id).map(|r| r.version);
                let current = existing.unwrap_or(0);
                if current != expected {
                    return Ok(vec![]);
                }
                let status = ChannelStatus::parse(params[8].as_str().unwrap_or("")).unwrap();
                rows.retain(|r| r.channel_id != id);
                rows.push(ChannelRecord {
                    channel_id: id,
                    network: params[1].as_str().unwrap().into(),
                    payer: params[2].as_str().unwrap().into(),
                    pay_to: params[3].as_str().unwrap().into(),
                    asset: params[4].as_str().unwrap().into(),
                    commitment_key: params[5].as_str().unwrap().into(),
                    refund_waiting_period: params[6].as_u64().unwrap_or(0),
                    registered_at: params[7].as_u64().unwrap_or(0),
                    status,
                    version,
                    latest: None,
                    pending: None,
                    settlement: None,
                });
                return Ok(vec![vec![("ok".into(), Value::from(1))]]);
            }
            if sql.starts_with("SELECT") && sql.contains("WHERE channel_id = $1") {
                let id = params[0].as_str().unwrap_or_default();
                let rows = self.rows.lock().unwrap();
                return Ok(rows
                    .iter()
                    .find(|r| r.channel_id == id)
                    .map(|r| {
                        vec![vec![
                            ("channel_id".into(), Value::from(r.channel_id.clone())),
                            ("network".into(), Value::from(r.network.clone())),
                            ("payer".into(), Value::from(r.payer.clone())),
                            ("pay_to".into(), Value::from(r.pay_to.clone())),
                            ("asset".into(), Value::from(r.asset.clone())),
                            (
                                "commitment_key".into(),
                                Value::from(r.commitment_key.clone()),
                            ),
                            (
                                "refund_waiting_period".into(),
                                Value::from(r.refund_waiting_period),
                            ),
                            ("registered_at".into(), Value::from(r.registered_at)),
                            ("status".into(), Value::from(r.status.as_str())),
                            ("version".into(), Value::from(r.version)),
                            ("latest".into(), Value::Null),
                            ("pending".into(), Value::Null),
                            ("settlement".into(), Value::Null),
                        ]]
                    })
                    .unwrap_or_default());
            }
            if sql.starts_with("SELECT") {
                let rows = self.rows.lock().unwrap();
                return Ok(rows
                    .iter()
                    .map(|r| {
                        vec![
                            ("channel_id".into(), Value::from(r.channel_id.clone())),
                            ("network".into(), Value::from(r.network.clone())),
                            ("payer".into(), Value::from(r.payer.clone())),
                            ("pay_to".into(), Value::from(r.pay_to.clone())),
                            ("asset".into(), Value::from(r.asset.clone())),
                            (
                                "commitment_key".into(),
                                Value::from(r.commitment_key.clone()),
                            ),
                            (
                                "refund_waiting_period".into(),
                                Value::from(r.refund_waiting_period),
                            ),
                            ("registered_at".into(), Value::from(r.registered_at)),
                            ("status".into(), Value::from(r.status.as_str())),
                            ("version".into(), Value::from(r.version)),
                            ("latest".into(), Value::Null),
                            ("pending".into(), Value::Null),
                            ("settlement".into(), Value::Null),
                        ]
                    })
                    .collect());
            }
            Ok(vec![])
        }
    }

    fn record(id: &str, version: u64) -> ChannelRecord {
        ChannelRecord {
            channel_id: id.into(),
            network: "testnet".into(),
            payer: "G".into(),
            pay_to: "G".into(),
            asset: "C".into(),
            commitment_key: "G".into(),
            refund_waiting_period: 0,
            registered_at: 1,
            status: ChannelStatus::Open,
            version,
            latest: None,
            pending: None,
            settlement: None,
        }
    }

    #[test]
    fn postgres_cas_rejects_stale_version() {
        let store = PostgresChannelStore::new(FakePg::default());
        assert!(store.compare_and_set("ch", 0, &record("ch", 1)).unwrap());
        assert!(!store.compare_and_set("ch", 0, &record("ch", 1)).unwrap());
        assert!(store.compare_and_set("ch", 1, &record("ch", 2)).unwrap());
        assert_eq!(store.get("ch").unwrap().unwrap().version, 2);
    }

    #[test]
    fn migrations_are_versioned() {
        assert_eq!(MIGRATIONS[0].0, 1);
        assert!(MIGRATION_0001.contains("tollway_channels"));
    }
}
