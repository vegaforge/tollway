//! Persistent client receipt store on SQLite.
//!
//! Same schema as `packages/client/src/sqlite-store.ts` (schema version 1). Rows
//! are keyed by receipt id and ordered by `(issuedAt, id)` descending, with an
//! opaque base64 cursor. Every filter value is a bound parameter.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

/// The schema this build writes. A file from another version is refused.
pub const SCHEMA_VERSION: i64 = 1;
pub const DEFAULT_PAGE_SIZE: usize = 100;
pub const MAX_PAGE_SIZE: usize = 1000;

/// A receipt row. Fields map to the columns of the `receipts` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredReceipt {
    pub id: String,
    /// UTC ISO 8601. String comparison is time comparison.
    pub issued_at: String,
    /// Counterparty the agent paid.
    pub payee: String,
    pub asset: String,
    pub model: String,
    pub resource: String,
    pub network: String,
    pub payer: String,
    /// Base units, decimal string.
    pub amount: String,
    /// The full signed receipt as JSON, returned on read.
    pub receipt: Value,
}

impl StoredReceipt {
    /// Extracts the indexed columns from a signed receipt: `{ "receipt": body,
    /// "signature": ... }`, the shape the gate returns in `TOLLWAY-RECEIPT`. The
    /// whole signed receipt is kept; only its body is read for the columns.
    pub fn from_json(receipt: Value) -> Result<Self> {
        if !receipt.get("signature").is_some_and(Value::is_object) {
            return Err(Error::CorruptReceipt(
                "receipt has no signature object".into(),
            ));
        }
        let body = receipt
            .get("receipt")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::CorruptReceipt("receipt has no receipt body".into()))?;
        let field = |name: &str| -> Result<String> {
            body.get(name)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| {
                    Error::CorruptReceipt(format!("receipt body has no string field {name}"))
                })
        };
        let amount = field("amount")?;
        crate::parse_amount(&amount).map_err(|_| {
            Error::CorruptReceipt(format!(
                "receipt amount {amount:?} is not an integer string"
            ))
        })?;
        Ok(Self {
            id: field("id")?,
            issued_at: field("issuedAt")?,
            payee: field("payee")?,
            asset: field("asset")?,
            model: field("model")?,
            resource: field("resource")?,
            network: field("network")?,
            payer: field("payer")?,
            amount,
            receipt,
        })
    }
}

/// Query filter. Bounds on `from` and `to` are inclusive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiptFilter {
    /// Counterparty (payee) to match.
    pub payee: Option<String>,
    pub resource: Option<String>,
    pub asset: Option<String>,
    pub model: Option<String>,
    /// Lower bound on `issuedAt`, UTC ISO 8601.
    pub from: Option<String>,
    /// Upper bound on `issuedAt`, UTC ISO 8601.
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryPage {
    pub items: Vec<StoredReceipt>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    #[serde(rename = "issuedAt")]
    issued_at: String,
    id: String,
}

pub struct SqliteReceiptStore {
    conn: Connection,
}

impl SqliteReceiptStore {
    /// Opens or creates the store at `path`. Use `":memory:"` for a throwaway store.
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS receipts (
                id TEXT PRIMARY KEY,
                issuedAt TEXT NOT NULL,
                payee TEXT NOT NULL,
                asset TEXT NOT NULL,
                model TEXT NOT NULL,
                resource TEXT NOT NULL,
                network TEXT NOT NULL,
                payer TEXT NOT NULL,
                amount TEXT NOT NULL,
                receipt TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS receipts_issued_at ON receipts (issuedAt, id);
            CREATE INDEX IF NOT EXISTS receipts_payee ON receipts (payee);
            CREATE INDEX IF NOT EXISTS receipts_asset ON receipts (asset);
            CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);",
        )?;
        let version: Option<i64> = conn
            .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        match version {
            None => {
                conn.execute(
                    "INSERT INTO schema_version (version) VALUES (?1)",
                    [SCHEMA_VERSION],
                )?;
            }
            Some(v) if v != SCHEMA_VERSION => {
                return Err(Error::CorruptReceipt(format!(
                    "store uses schema version {v}, this build writes {SCHEMA_VERSION}"
                )));
            }
            Some(_) => {}
        }
        Ok(Self { conn })
    }

    /// Stores a signed receipt. Re-inserting the same id is a no-op.
    pub fn insert(&self, receipt: Value) -> Result<()> {
        let row = StoredReceipt::from_json(receipt)?;
        let text = serde_json::to_string(&row.receipt)?;
        self.conn.execute(
            "INSERT OR IGNORE INTO receipts
                (id, issuedAt, payee, asset, model, resource, network, payer, amount, receipt)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                row.id,
                row.issued_at,
                row.payee,
                row.asset,
                row.model,
                row.resource,
                row.network,
                row.payer,
                row.amount,
                text
            ],
        )?;
        Ok(())
    }

    /// Returns one page of receipts, newest first, matching `filter`.
    pub fn query(
        &self,
        filter: &ReceiptFilter,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<QueryPage> {
        let limit = limit.unwrap_or(DEFAULT_PAGE_SIZE).clamp(1, MAX_PAGE_SIZE);
        let mut clauses: Vec<&str> = Vec::new();
        let mut params: Vec<String> = Vec::new();
        let mut add = |clause: &'static str, value: &Option<String>| {
            if let Some(v) = value {
                clauses.push(clause);
                params.push(v.clone());
            }
        };
        add("payee = ?", &filter.payee);
        add("resource = ?", &filter.resource);
        add("asset = ?", &filter.asset);
        add("model = ?", &filter.model);
        add("issuedAt >= ?", &filter.from);
        add("issuedAt <= ?", &filter.to);

        if let Some(raw) = cursor {
            let bad = || Error::InvalidCursor("receipt cursor is malformed".into());
            let bytes = B64.decode(raw).map_err(|_| bad())?;
            let c: Cursor = serde_json::from_slice(&bytes).map_err(|_| bad())?;
            if c.issued_at.is_empty() || c.id.is_empty() {
                return Err(bad());
            }
            clauses.push("(issuedAt < ? OR (issuedAt = ? AND id < ?))");
            params.push(c.issued_at.clone());
            params.push(c.issued_at);
            params.push(c.id);
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        // Fetch one extra row to know whether another page exists.
        let sql = format!(
            "SELECT id, issuedAt, payee, asset, model, resource, network, payer, amount, receipt
             FROM receipts {where_sql} ORDER BY issuedAt DESC, id DESC LIMIT {}",
            limit + 1
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;

        let mut items = Vec::new();
        for row in rows {
            let (id, issued_at, payee, asset, model, resource, network, payer, amount, text) = row?;
            let receipt: Value = serde_json::from_str(&text)
                .map_err(|_| Error::CorruptReceipt(format!("row {id} is not JSON")))?;
            items.push(StoredReceipt {
                id,
                issued_at,
                payee,
                asset,
                model,
                resource,
                network,
                payer,
                amount,
                receipt,
            });
        }

        let next_cursor = if items.len() > limit {
            items.truncate(limit);
            let last = items.last().expect("limit is at least 1");
            let json = serde_json::to_vec(&Cursor {
                issued_at: last.issued_at.clone(),
                id: last.id.clone(),
            })?;
            Some(B64.encode(json))
        } else {
            None
        };
        Ok(QueryPage { items, next_cursor })
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredReceipt>> {
        let text: Option<String> = self
            .conn
            .query_row("SELECT receipt FROM receipts WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        match text {
            None => Ok(None),
            Some(text) => {
                let receipt: Value = serde_json::from_str(&text)
                    .map_err(|_| Error::CorruptReceipt(format!("row {id} is not JSON")))?;
                Ok(Some(StoredReceipt::from_json(receipt)?))
            }
        }
    }
}
