//! Policy load, budget check and decision simulation.
//!
//! Matches the policy conformance vectors under `spec/vectors/policy.json`:
//! a `policyVersion` document with `budgets.daily` (base units as a decimal
//! string) and optional `budgets.timezone` (only `UTC` is evaluated here).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::{parse_amount, Error, Result};

/// A payment intent the policy is asked to allow or refuse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyIntent {
    pub payee: String,
    pub resource: String,
    pub amount: String,
    pub asset: String,
    pub model: String,
}

/// A historical payment that already consumed budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyHistoryEntry {
    #[serde(default = "default_kind")]
    pub kind: String,
    pub at: String,
    pub intent: PolicyIntent,
}

fn default_kind() -> String {
    "payment".into()
}

/// Budgets a policy can enforce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PolicyBudgets {
    /// Base units as a decimal string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

/// A loaded policy document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub policy_version: u32,
    #[serde(default)]
    pub budgets: PolicyBudgets,
}

/// The allow/refuse answer and the rule that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDecision {
    pub allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Policy {
    /// Parses a policy document. Unknown fields are preserved by `serde` only
    /// on the typed subset; the version must be 1.
    pub fn load(value: &Value) -> Result<Self> {
        let policy: Policy = serde_json::from_value(value.clone())
            .map_err(|e| Error::InvalidHeader(format!("policy: {e}")))?;
        if policy.policy_version != 1 {
            return Err(Error::InvalidHeader(format!(
                "policyVersion {} is not supported",
                policy.policy_version
            )));
        }
        if let Some(daily) = &policy.budgets.daily {
            parse_amount(daily)?;
        }
        if let Some(tz) = &policy.budgets.timezone {
            if tz != "UTC" {
                return Err(Error::InvalidHeader(format!(
                    "budget timezone {tz} is not supported (UTC only)"
                )));
            }
        }
        Ok(policy)
    }

    pub fn load_str(text: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(text)?;
        Self::load(&value)
    }

    /// Evaluates `request` against `history` at `now` (ISO-8601, used only to
    /// window the daily budget).
    pub fn evaluate(
        &self,
        history: &[PolicyHistoryEntry],
        request: &PolicyIntent,
        now: &str,
    ) -> PolicyDecision {
        let Some(daily) = self.budgets.daily.as_deref() else {
            return PolicyDecision {
                allowed: true,
                rule: None,
                detail: None,
            };
        };
        let Ok(limit) = parse_amount(daily) else {
            return PolicyDecision {
                allowed: false,
                rule: Some("budget".into()),
                detail: Some("daily budget is not an integer string".into()),
            };
        };
        let Ok(requested) = parse_amount(&request.amount) else {
            return PolicyDecision {
                allowed: false,
                rule: Some("budget".into()),
                detail: Some(format!(
                    "amount {:?} is not an integer string",
                    request.amount
                )),
            };
        };
        let day = day_prefix(now);
        let mut spent: BTreeMap<String, u128> = BTreeMap::new();
        for entry in history {
            if entry.kind != "payment" {
                continue;
            }
            if day_prefix(&entry.at) != day {
                continue;
            }
            if entry.intent.asset != request.asset {
                continue;
            }
            let Ok(amount) = parse_amount(&entry.intent.amount) else {
                continue;
            };
            *spent.entry(entry.intent.asset.clone()).or_insert(0) += amount;
        }
        let used = spent.get(&request.asset).copied().unwrap_or(0);
        let total = used.saturating_add(requested);
        if total > limit {
            return PolicyDecision {
                allowed: false,
                rule: Some("budget".into()),
                detail: Some(format!(
                    "daily budget exceeded for {}: {total} > {limit}",
                    request.asset
                )),
            };
        }
        PolicyDecision {
            allowed: true,
            rule: None,
            detail: None,
        }
    }

    /// JSON trace for `policy simulate`, matching the vector `trace` shape's
    /// minimum fields.
    pub fn simulate(
        &self,
        history: &[PolicyHistoryEntry],
        request: &PolicyIntent,
        now: &str,
    ) -> Value {
        let decision = self.evaluate(history, request, now);
        json!({
            "version": 1,
            "mode": "simulate",
            "evaluatedAt": now,
            "intent": request,
            "decision": decision,
        })
    }
}

fn day_prefix(iso: &str) -> &str {
    // `YYYY-MM-DD` is a prefix of every ISO-8601 timestamp in the vectors.
    let end = iso.len().min(10);
    &iso[..end]
}

#[cfg(test)]
mod tests {
    use super::{Policy, PolicyHistoryEntry, PolicyIntent};
    use serde_json::json;

    fn intent(amount: &str) -> PolicyIntent {
        PolicyIntent {
            payee: "GSERVICE".into(),
            resource: "/api/quotes".into(),
            amount: amount.into(),
            asset: "USDC:GA5Z".into(),
            model: "x402".into(),
        }
    }

    #[test]
    fn daily_budget_allows_within() {
        let policy = Policy::load(&json!({
            "policyVersion": 1,
            "budgets": {"daily": "100", "timezone": "UTC"}
        }))
        .unwrap();
        let history = vec![PolicyHistoryEntry {
            kind: "payment".into(),
            at: "2026-06-10T11:55:00Z".into(),
            intent: intent("40"),
        }];
        let decision = policy.evaluate(&history, &intent("50"), "2026-06-10T12:00:00Z");
        assert!(decision.allowed);
    }

    #[test]
    fn daily_budget_refuses_over() {
        let policy = Policy::load(&json!({
            "policyVersion": 1,
            "budgets": {"daily": "100"}
        }))
        .unwrap();
        let history = vec![PolicyHistoryEntry {
            kind: "payment".into(),
            at: "2026-06-10T11:55:00Z".into(),
            intent: intent("40"),
        }];
        let decision = policy.evaluate(&history, &intent("70"), "2026-06-10T12:00:00Z");
        assert!(!decision.allowed);
        assert_eq!(decision.rule.as_deref(), Some("budget"));
    }
}
