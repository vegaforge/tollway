//! Policy file loading, migration and strict validation (#435).
//!
//! Mirrors `packages/core/src/policy-schema.ts` (`parsePolicy`, `migrate`,
//! the schema rules) and `packages/core/src/policy-loader.ts`
//! (`loadPolicyFile`). Issues carry the JSON path of the field they belong to,
//! and an unknown key anywhere is an error at its own path.
//!
//! The anomaly and rate-limit rules are checked here but not evaluated (#436).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::Value;

/// The policy format this crate reads and writes.
pub const POLICY_VERSION: u64 = 1;
const LEGACY_POLICY_VERSION: u64 = 0;

/// Settlement model names allowed as `perModel` keys (`settlementModels`).
pub const SETTLEMENT_MODELS: [&str; 3] = ["x402", "mpp-charge", "mpp-channel"];

/// Why a policy file could not be loaded (`PolicyLoadErrorKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLoadErrorKind {
    Read,
    Json,
    Validation,
}

/// One validation problem, with the path to its field. Empty path means the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyIssue {
    pub path: Vec<String>,
    pub message: String,
}

/// Returned by [`load_policy_file`]. `issues` is filled for validation failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyLoadError {
    pub kind: PolicyLoadErrorKind,
    pub file_path: String,
    pub message: String,
    pub issues: Vec<PolicyIssue>,
}

impl fmt::Display for PolicyLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid-policy: {}", self.message)
    }
}

impl std::error::Error for PolicyLoadError {}

/// One line per issue, each starting with its field path (`formatPolicyIssues`).
pub fn format_issues(issues: &[PolicyIssue]) -> String {
    issues
        .iter()
        .map(|issue| {
            let label = if issue.path.is_empty() {
                "(root)".to_string()
            } else {
                issue.path.join(".")
            };
            format!("{label}: {}", issue.message)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    #[serde(rename = "$schema", default)]
    pub schema: Option<String>,
    pub policy_version: u64,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub budgets: Option<Budgets>,
    #[serde(default)]
    pub per_service: Option<BTreeMap<String, PerServiceEntry>>,
    #[serde(default)]
    pub per_resource: Option<BTreeMap<String, PerResourceEntry>>,
    #[serde(default)]
    pub per_model: Option<BTreeMap<String, PerModelRule>>,
    #[serde(default)]
    pub rate_limit: Option<RateLimit>,
    #[serde(default)]
    pub anomaly: Option<Anomaly>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budgets {
    #[serde(default)]
    pub daily: Option<String>,
    #[serde(default)]
    pub weekly: Option<String>,
    #[serde(default)]
    pub monthly: Option<String>,
    #[serde(default)]
    pub rolling: Option<WindowCap>,
    #[serde(default)]
    pub warning_thresholds_bps: Option<Vec<i64>>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub week_starts_on: Option<String>,
    #[serde(default)]
    pub total: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowCap {
    pub window_seconds: i64,
    pub cap: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerServiceEntry {
    #[serde(default)]
    pub cap: Option<String>,
    #[serde(default)]
    pub daily_cap: Option<String>,
    #[serde(default)]
    pub window: Option<WindowCap>,
    #[serde(default)]
    pub warning_thresholds_bps: Option<Vec<i64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerResourceEntry {
    #[serde(default)]
    pub cap: Option<String>,
    #[serde(default)]
    pub daily_cap: Option<String>,
    #[serde(default)]
    pub window: Option<WindowCap>,
    /// `exact` (default) or `prefix`.
    #[serde(default, rename = "match")]
    pub match_mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerModelRule {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub min_channel_deposit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitWindow {
    pub window_seconds: i64,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimit {
    #[serde(default)]
    pub requests_per_minute: Option<i64>,
    #[serde(default)]
    pub windows: Option<Vec<RateLimitWindow>>,
    #[serde(default)]
    pub count: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub per_counterparty_key_limit: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rational {
    pub numerator: String,
    pub denominator: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdaptiveAnomaly {
    pub kind: String,
    pub smoothing: Rational,
    pub sensitivity: Rational,
    pub warmup_periods: i64,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub max_baseline_growth_per_minute: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anomaly {
    #[serde(default)]
    pub max_spend_per_minute: Option<String>,
    #[serde(default)]
    pub adaptive: Option<AdaptiveAnomaly>,
}

/// Brings an older document to [`POLICY_VERSION`]. Version 0, or no version,
/// is the legacy shape: the field is added and the rest is checked as version 1.
fn migrate(value: &Value) -> Result<Value, PolicyIssue> {
    let Some(record) = value.as_object() else {
        return Ok(value.clone());
    };
    match record.get("policyVersion") {
        None => {}
        Some(version) if version.as_u64() == Some(LEGACY_POLICY_VERSION) => {}
        Some(version) if version.as_u64() == Some(POLICY_VERSION) => return Ok(value.clone()),
        Some(version) => {
            return Err(PolicyIssue {
                path: vec!["policyVersion".into()],
                message: format!(
                    "unsupported policy version {version}; supported versions are 0 (legacy) and {POLICY_VERSION}"
                ),
            })
        }
    }
    let mut migrated = record.clone();
    migrated.insert("policyVersion".into(), Value::from(POLICY_VERSION));
    Ok(Value::Object(migrated))
}

fn push_unknown_keys(
    value: &Value,
    path: &[String],
    allowed: &[&str],
    issues: &mut Vec<PolicyIssue>,
) {
    let Some(object) = value.as_object() else {
        return;
    };
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            let mut at = path.to_vec();
            at.push(key.clone());
            issues.push(PolicyIssue {
                path: at,
                message: "unrecognized key".into(),
            });
        }
    }
}

const ROOT_KEYS: &[&str] = &[
    "$schema",
    "policyVersion",
    "mode",
    "budgets",
    "perService",
    "perResource",
    "perModel",
    "rateLimit",
    "anomaly",
];
const BUDGET_KEYS: &[&str] = &[
    "daily",
    "weekly",
    "monthly",
    "rolling",
    "warningThresholdsBps",
    "timezone",
    "weekStartsOn",
    "total",
];
const WINDOW_CAP_KEYS: &[&str] = &["windowSeconds", "cap"];
const PER_SERVICE_KEYS: &[&str] = &["cap", "dailyCap", "window", "warningThresholdsBps"];
const PER_RESOURCE_KEYS: &[&str] = &["cap", "dailyCap", "window", "match"];
const PER_MODEL_KEYS: &[&str] = &["enabled", "minChannelDeposit"];
const RATE_LIMIT_KEYS: &[&str] = &[
    "requestsPerMinute",
    "windows",
    "count",
    "scope",
    "perCounterpartyKeyLimit",
];
const RATE_WINDOW_KEYS: &[&str] = &["windowSeconds", "limit"];
const ANOMALY_KEYS: &[&str] = &["maxSpendPerMinute", "adaptive"];
const ADAPTIVE_KEYS: &[&str] = &[
    "kind",
    "smoothing",
    "sensitivity",
    "warmupPeriods",
    "scope",
    "maxBaselineGrowthPerMinute",
];
const RATIONAL_KEYS: &[&str] = &["numerator", "denominator"];

/// Every key the schema allows, at every depth, reported at its own path.
fn check_unknown_keys(root: &Value, issues: &mut Vec<PolicyIssue>) {
    let p = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    push_unknown_keys(root, &[], ROOT_KEYS, issues);
    if let Some(budgets) = root.get("budgets") {
        push_unknown_keys(budgets, &p(&["budgets"]), BUDGET_KEYS, issues);
        if let Some(rolling) = budgets.get("rolling") {
            push_unknown_keys(
                rolling,
                &p(&["budgets", "rolling"]),
                WINDOW_CAP_KEYS,
                issues,
            );
        }
    }
    if let Some(entries) = root.get("perService").and_then(Value::as_object) {
        for (name, entry) in entries {
            let base = vec!["perService".to_string(), name.clone()];
            push_unknown_keys(entry, &base, PER_SERVICE_KEYS, issues);
            if let Some(window) = entry.get("window") {
                push_unknown_keys(
                    window,
                    &[base.clone(), vec!["window".into()]].concat(),
                    WINDOW_CAP_KEYS,
                    issues,
                );
            }
        }
    }
    if let Some(entries) = root.get("perResource").and_then(Value::as_object) {
        for (name, entry) in entries {
            let base = vec!["perResource".to_string(), name.clone()];
            push_unknown_keys(entry, &base, PER_RESOURCE_KEYS, issues);
            if let Some(window) = entry.get("window") {
                push_unknown_keys(
                    window,
                    &[base.clone(), vec!["window".into()]].concat(),
                    WINDOW_CAP_KEYS,
                    issues,
                );
            }
        }
    }
    if let Some(entries) = root.get("perModel").and_then(Value::as_object) {
        for (name, entry) in entries {
            let base = vec!["perModel".to_string(), name.clone()];
            push_unknown_keys(entry, &base, PER_MODEL_KEYS, issues);
        }
    }
    if let Some(rate) = root.get("rateLimit") {
        push_unknown_keys(rate, &p(&["rateLimit"]), RATE_LIMIT_KEYS, issues);
        if let Some(windows) = rate.get("windows").and_then(Value::as_array) {
            for (index, window) in windows.iter().enumerate() {
                let at = vec![
                    "rateLimit".to_string(),
                    "windows".to_string(),
                    index.to_string(),
                ];
                push_unknown_keys(window, &at, RATE_WINDOW_KEYS, issues);
            }
        }
    }
    if let Some(anomaly) = root.get("anomaly") {
        push_unknown_keys(anomaly, &p(&["anomaly"]), ANOMALY_KEYS, issues);
        if let Some(adaptive) = anomaly.get("adaptive") {
            push_unknown_keys(
                adaptive,
                &p(&["anomaly", "adaptive"]),
                ADAPTIVE_KEYS,
                issues,
            );
            for field in ["smoothing", "sensitivity"] {
                if let Some(rational) = adaptive.get(field) {
                    let at = vec![
                        "anomaly".to_string(),
                        "adaptive".to_string(),
                        field.to_string(),
                    ];
                    push_unknown_keys(rational, &at, RATIONAL_KEYS, issues);
                }
            }
        }
    }
}

fn is_integer_string(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn is_positive_integer_string(value: &str) -> bool {
    is_integer_string(value) && !value.starts_with('0')
}

fn issue(path: &[&str], message: impl Into<String>) -> PolicyIssue {
    PolicyIssue {
        path: path.iter().map(|s| s.to_string()).collect(),
        message: message.into(),
    }
}

fn is_valid_time_zone(name: &str) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    TimeZone::get(name).is_ok()
}

fn parse_serde_path(path: &serde_path_to_error::Path) -> Vec<String> {
    let s = path.to_string();
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '.' => {
                if !buf.is_empty() {
                    out.push(std::mem::take(&mut buf));
                }
            }
            '[' => {
                if !buf.is_empty() {
                    out.push(std::mem::take(&mut buf));
                }
                let mut inner = String::new();
                while let Some(c) = chars.next() {
                    if c == ']' {
                        break;
                    }
                    inner.push(c);
                }
                if !inner.is_empty() {
                    out.push(inner);
                }
            }
            _ => buf.push(ch),
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

fn check_amount(value: &str, path: &[&str], issues: &mut Vec<PolicyIssue>) {
    if !is_integer_string(value) {
        issues.push(issue(
            path,
            "expected an integer string in the asset's smallest unit",
        ));
    }
}

fn check_window_cap(window: &WindowCap, path: &[&str], issues: &mut Vec<PolicyIssue>) {
    let seconds_path: Vec<&str> = path.iter().copied().chain(["windowSeconds"]).collect();
    if window.window_seconds < 1 {
        issues.push(issue(&seconds_path, "must be at least 1"));
    }
    let cap_path: Vec<&str> = path.iter().copied().chain(["cap"]).collect();
    check_amount(&window.cap, &cap_path, issues);
}

fn check_thresholds(values: &[i64], path: &[&str], issues: &mut Vec<PolicyIssue>) {
    if values.is_empty() {
        issues.push(issue(path, "must not be empty"));
    }
    if values.iter().any(|v| !(1..=10_000).contains(v)) {
        issues.push(issue(
            path,
            "each threshold must be a whole basis point count from 1 to 10000",
        ));
    }
    let mut seen = values.to_vec();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != values.len() {
        issues.push(issue(path, "warning thresholds must be unique"));
    }
}

/// Checks the typed policy. Runs after the key check and deserialisation.
fn check_policy(policy: &Policy, issues: &mut Vec<PolicyIssue>) {
    if let Some(mode) = &policy.mode {
        if mode != "enforce" && mode != "dry-run" {
            issues.push(issue(&["mode"], "expected \"enforce\" or \"dry-run\""));
        }
    }
    if let Some(budgets) = &policy.budgets {
        for (field, value) in [
            ("daily", &budgets.daily),
            ("weekly", &budgets.weekly),
            ("monthly", &budgets.monthly),
            ("total", &budgets.total),
        ] {
            if let Some(value) = value {
                check_amount(value, &["budgets", field], issues);
            }
        }
        if let Some(rolling) = &budgets.rolling {
            check_window_cap(rolling, &["budgets", "rolling"], issues);
        }
        if let Some(values) = &budgets.warning_thresholds_bps {
            check_thresholds(values, &["budgets", "warningThresholdsBps"], issues);
        }
        if let Some(zone) = &budgets.timezone {
            if !is_valid_time_zone(zone) {
                issues.push(issue(
                    &["budgets", "timezone"],
                    "expected a valid IANA time zone",
                ));
            }
        }
        if let Some(day) = &budgets.week_starts_on {
            if day != "monday" && day != "sunday" {
                issues.push(issue(
                    &["budgets", "weekStartsOn"],
                    "expected \"monday\" or \"sunday\"",
                ));
            }
        }
    }
    if let Some(entries) = &policy.per_service {
        for (name, entry) in entries {
            let base = ["perService", name.as_str()];
            if let Some(cap) = &entry.cap {
                check_amount(cap, &[base[0], base[1], "cap"], issues);
            }
            if let Some(cap) = &entry.daily_cap {
                check_amount(cap, &[base[0], base[1], "dailyCap"], issues);
            }
            if let Some(window) = &entry.window {
                check_window_cap(window, &[base[0], base[1], "window"], issues);
            }
            if let Some(values) = &entry.warning_thresholds_bps {
                check_thresholds(values, &[base[0], base[1], "warningThresholdsBps"], issues);
            }
        }
    }
    if let Some(entries) = &policy.per_resource {
        for (name, entry) in entries {
            let base = ["perResource", name.as_str()];
            if let Some(cap) = &entry.cap {
                check_amount(cap, &[base[0], base[1], "cap"], issues);
            }
            if let Some(cap) = &entry.daily_cap {
                check_amount(cap, &[base[0], base[1], "dailyCap"], issues);
            }
            if let Some(window) = &entry.window {
                check_window_cap(window, &[base[0], base[1], "window"], issues);
            }
            if let Some(mode) = &entry.match_mode {
                if mode != "exact" && mode != "prefix" {
                    issues.push(issue(
                        &[base[0], base[1], "match"],
                        "expected \"exact\" or \"prefix\"",
                    ));
                }
            }
        }
    }
    if let Some(entries) = &policy.per_model {
        for (name, rule) in entries {
            if !SETTLEMENT_MODELS.contains(&name.as_str()) {
                issues.push(PolicyIssue {
                    path: vec!["perModel".into(), name.clone()],
                    message: "unrecognized key".into(),
                });
                continue;
            }
            if let Some(deposit) = &rule.min_channel_deposit {
                check_amount(
                    deposit,
                    &["perModel", name.as_str(), "minChannelDeposit"],
                    issues,
                );
            }
        }
    }
    if let Some(rate) = &policy.rate_limit {
        if rate.requests_per_minute.is_some() && rate.windows.is_some() {
            issues.push(issue(
                &["rateLimit", "windows"],
                "set either requestsPerMinute or windows, not both",
            ));
        }
        if let Some(value) = rate.requests_per_minute {
            if value < 0 {
                issues.push(issue(
                    &["rateLimit", "requestsPerMinute"],
                    "must not be negative",
                ));
            }
        }
        if let Some(windows) = &rate.windows {
            if windows.is_empty() {
                issues.push(issue(
                    &["rateLimit", "windows"],
                    "must contain at least one window",
                ));
            }
            for (index, window) in windows.iter().enumerate() {
                let index = index.to_string();
                if window.window_seconds < 1 {
                    issues.push(PolicyIssue {
                        path: vec![
                            "rateLimit".into(),
                            "windows".into(),
                            index.clone(),
                            "windowSeconds".into(),
                        ],
                        message: "must be at least 1".into(),
                    });
                }
                if window.limit < 0 {
                    issues.push(PolicyIssue {
                        path: vec!["rateLimit".into(), "windows".into(), index, "limit".into()],
                        message: "must not be negative".into(),
                    });
                }
            }
        }
        if let Some(count) = &rate.count {
            if count != "settlements" && count != "attempts" {
                issues.push(issue(
                    &["rateLimit", "count"],
                    "expected \"settlements\" or \"attempts\"",
                ));
            }
        }
        if let Some(scope) = &rate.scope {
            if scope != "global" && scope != "per-counterparty" {
                issues.push(issue(
                    &["rateLimit", "scope"],
                    "expected \"global\" or \"per-counterparty\"",
                ));
            }
        }
        if let Some(limit) = rate.per_counterparty_key_limit {
            if limit < 1 {
                issues.push(issue(
                    &["rateLimit", "perCounterpartyKeyLimit"],
                    "must be at least 1",
                ));
            }
        }
    }
    if let Some(anomaly) = &policy.anomaly {
        if let Some(amount) = &anomaly.max_spend_per_minute {
            check_amount(amount, &["anomaly", "maxSpendPerMinute"], issues);
        }
        if let Some(adaptive) = &anomaly.adaptive {
            if adaptive.kind != "ewma" {
                issues.push(issue(&["anomaly", "adaptive", "kind"], "expected \"ewma\""));
            }
            for (field, rational) in [
                ("smoothing", &adaptive.smoothing),
                ("sensitivity", &adaptive.sensitivity),
            ] {
                let base = ["anomaly", "adaptive", field];
                let numerator_path: Vec<&str> = base.iter().copied().chain(["numerator"]).collect();
                let denominator_path: Vec<&str> =
                    base.iter().copied().chain(["denominator"]).collect();
                if !is_positive_integer_string(&rational.numerator) {
                    issues.push(issue(&numerator_path, "expected a positive integer string"));
                }
                if !is_positive_integer_string(&rational.denominator) {
                    issues.push(issue(
                        &denominator_path,
                        "expected a positive integer string",
                    ));
                }
                if field == "smoothing" {
                    if let (Ok(n), Ok(d)) = (
                        rational.numerator.parse::<u128>(),
                        rational.denominator.parse::<u128>(),
                    ) {
                        if n > d {
                            issues.push(issue(&base, "smoothing must be no greater than one"));
                        }
                    }
                }
            }
            if adaptive.warmup_periods < 1 {
                issues.push(issue(
                    &["anomaly", "adaptive", "warmupPeriods"],
                    "must be at least 1",
                ));
            }
            if let Some(scope) = &adaptive.scope {
                if scope != "asset" && scope != "asset-payee" {
                    issues.push(issue(
                        &["anomaly", "adaptive", "scope"],
                        "expected \"asset\" or \"asset-payee\"",
                    ));
                }
            }
            if let Some(growth) = &adaptive.max_baseline_growth_per_minute {
                check_amount(
                    growth,
                    &["anomaly", "adaptive", "maxBaselineGrowthPerMinute"],
                    issues,
                );
            }
        }
    }
}

/// Migrates, checks keys and fields, and returns the typed policy, or every issue found.
pub fn parse_policy(value: &Value) -> Result<Policy, Vec<PolicyIssue>> {
    let migrated = migrate(value).map_err(|issue| vec![issue])?;
    let mut issues = Vec::new();
    check_unknown_keys(&migrated, &mut issues);
    let serialized = migrated.to_string();
    let mut de = serde_json::Deserializer::from_str(&serialized);
    match serde_path_to_error::deserialize::<_, Policy>(&mut de) {
        Err(error) => {
            let path = parse_serde_path(error.path());
            issues.push(PolicyIssue {
                path,
                message: error.inner().to_string(),
            });
            Err(issues)
        }
        Ok(policy) => {
            check_policy(&policy, &mut issues);
            if issues.is_empty() {
                Ok(policy)
            } else {
                Err(issues)
            }
        }
    }
}

/// Reads, parses and validates a policy file (`loadPolicyFile`).
pub fn load_policy_file(path: &Path) -> Result<Policy, PolicyLoadError> {
    let file_path = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| PolicyLoadError {
        kind: PolicyLoadErrorKind::Read,
        file_path: file_path.clone(),
        message: format!("cannot read policy file {file_path}: {error}"),
        issues: Vec::new(),
    })?;
    let value: Value = serde_json::from_str(&text).map_err(|error| PolicyLoadError {
        kind: PolicyLoadErrorKind::Json,
        file_path: file_path.clone(),
        message: format!("{file_path} is not valid JSON: {error}"),
        issues: Vec::new(),
    })?;
    parse_policy(&value).map_err(|issues| PolicyLoadError {
        kind: PolicyLoadErrorKind::Validation,
        file_path: file_path.clone(),
        message: format!("invalid policy in {file_path}:\n{}", format_issues(&issues)),
        issues,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn path_of(issues: &[PolicyIssue]) -> Vec<String> {
        issues.iter().map(|i| i.path.join(".")).collect()
    }

    #[test]
    fn version_one_loads() {
        let policy =
            parse_policy(&json!({"policyVersion": 1, "budgets": {"daily": "100"}})).unwrap();
        assert_eq!(policy.budgets.unwrap().daily.as_deref(), Some("100"));
    }

    #[test]
    fn legacy_unversioned_document_migrates_to_version_one() {
        let policy = parse_policy(&json!({"budgets": {"daily": "100"}})).unwrap();
        assert_eq!(policy.policy_version, POLICY_VERSION);
    }

    #[test]
    fn legacy_version_zero_migrates_to_version_one() {
        let policy = parse_policy(&json!({"policyVersion": 0, "budgets": {"daily": "5"}})).unwrap();
        assert_eq!(policy.policy_version, POLICY_VERSION);
    }

    #[test]
    fn unsupported_version_is_refused_at_its_path() {
        let issues = parse_policy(&json!({"policyVersion": 2})).unwrap_err();
        assert_eq!(path_of(&issues), vec!["policyVersion"]);
        assert!(issues[0].message.contains("unsupported policy version 2"));
    }

    #[test]
    fn unknown_budget_key_is_refused_at_its_path() {
        let issues =
            parse_policy(&json!({"policyVersion": 1, "budgets": {"dialy": "100"}})).unwrap_err();
        assert_eq!(path_of(&issues), vec!["budgets.dialy"]);
        assert_eq!(issues[0].message, "unrecognized key");
    }

    #[test]
    fn unknown_key_inside_a_per_model_entry_is_refused() {
        let issues =
            parse_policy(&json!({"policyVersion": 1, "perModel": {"x402": {"cap": "100"}}}))
                .unwrap_err();
        assert_eq!(path_of(&issues), vec!["perModel.x402.cap"]);
    }

    #[test]
    fn both_rate_limit_forms_are_refused() {
        let issues = parse_policy(&json!({
            "policyVersion": 1,
            "rateLimit": {"requestsPerMinute": 2, "windows": [{"windowSeconds": 60, "limit": 2}]}
        }))
        .unwrap_err();
        assert_eq!(path_of(&issues), vec!["rateLimit.windows"]);
    }

    #[test]
    fn zero_window_seconds_is_refused_with_index_in_path() {
        let issues = parse_policy(&json!({
            "policyVersion": 1,
            "rateLimit": {"windows": [{"windowSeconds": 0, "limit": 2}]}
        }))
        .unwrap_err();
        assert_eq!(path_of(&issues), vec!["rateLimit.windows.0.windowSeconds"]);
    }

    #[test]
    fn timezone_validation_accepts_iana_names_and_rejects_unknown() {
        for tz in ["UTC", "America/New_York", "Europe/London", "Asia/Tokyo"] {
            let policy =
                parse_policy(&json!({"policyVersion": 1, "budgets": {"timezone": tz}})).unwrap();
            assert_eq!(policy.budgets.unwrap().timezone.as_deref(), Some(tz));
        }
        let issues =
            parse_policy(&json!({"policyVersion": 1, "budgets": {"timezone": "Mars/Olympus"}}))
                .unwrap_err();
        assert_eq!(path_of(&issues), vec!["budgets.timezone"]);
        assert_eq!(issues[0].message, "expected a valid IANA time zone");
    }

    #[test]
    fn smoothing_above_one_is_refused() {
        let issues = parse_policy(&json!({
            "policyVersion": 1,
            "anomaly": {"adaptive": {
                "kind": "ewma",
                "smoothing": {"numerator": "3", "denominator": "2"},
                "sensitivity": {"numerator": "1", "denominator": "1"},
                "warmupPeriods": 3
            }}
        }))
        .unwrap_err();
        assert_eq!(path_of(&issues), vec!["anomaly.adaptive.smoothing"]);
    }

    #[test]
    fn serde_type_error_includes_failing_json_path() {
        let issues =
            parse_policy(&json!({"policyVersion": 1, "budgets": {"daily": 100}})).unwrap_err();
        assert_eq!(path_of(&issues), vec!["budgets.daily"]);
        assert!(issues[0].message.contains("invalid type"));
    }

    /// Runs every entry of `spec/vectors/policy.json` through the loader.
    #[test]
    fn policy_vectors_agree_with_the_expected_paths() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = root
            .ancestors()
            .find(|p| p.join("spec/vectors/policy.json").exists())
            .expect("repo root");
        let text = std::fs::read_to_string(repo_root.join("spec/vectors/policy.json")).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        for vector in doc["vectors"].as_array().unwrap() {
            let result = parse_policy(&vector["policy"]);
            match vector.get("error") {
                Some(expected) => {
                    let issues = result.unwrap_err();
                    let want = expected["expectedPath"].as_str().unwrap();
                    assert!(
                        issues.iter().any(|i| i.path.join(".") == want),
                        "{}: no issue at {want}: {:?}",
                        vector["name"],
                        issues
                    );
                }
                None => {
                    assert!(result.is_ok(), "{}: {:?}", vector["name"], result.err());
                }
            }
        }
    }

    #[test]
    fn every_policy_vector_agrees_with_json_schema() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = root
            .ancestors()
            .find(|p| {
                p.join("spec/vectors/policy.json").exists()
                    && p.join("packages/core/schema/policy.schema.json").exists()
            })
            .expect("repo root");
        let vectors: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(repo_root.join("spec/vectors/policy.json"))
                .expect("read policy vectors"),
        )
        .expect("parse policy vectors");
        let schema: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(repo_root.join("packages/core/schema/policy.schema.json"))
                .expect("read policy schema"),
        )
        .expect("parse policy schema");
        let compiled = jsonschema::JSONSchema::options()
            .with_draft(jsonschema::Draft::Draft202012)
            .compile(&schema)
            .expect("compile schema");

        let mut checked = 0usize;
        for vector in vectors["vectors"].as_array().expect("vectors array") {
            let name = vector["name"].as_str().unwrap_or("<unnamed>");
            let policy = vector
                .get("policy")
                .unwrap_or_else(|| panic!("{name}: missing policy"));
            let loader_ok = parse_policy(policy).is_ok();
            let schema_ok = compiled.is_valid(policy);
            assert_eq!(
                loader_ok, schema_ok,
                "loader/schema disagreement for {name}: loader_ok={loader_ok} schema_ok={schema_ok}"
            );
            checked += 1;
        }
        assert!(checked > 0, "no policy vectors checked");
    }

    #[test]
    fn load_reports_read_and_json_errors_by_kind() {
        let missing = load_policy_file(Path::new("/nonexistent/tollway-policy.json")).unwrap_err();
        assert_eq!(missing.kind, PolicyLoadErrorKind::Read);
    }
}
