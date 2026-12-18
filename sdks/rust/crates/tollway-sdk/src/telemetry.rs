//! OpenTelemetry span and metric names for the Rust gate and client.
//!
//! Names match the TypeScript observability package
//! (`packages/observability/`) and the Python SDK so a mixed-language system
//! shows one picture. Low-cardinality attributes only: never record secrets,
//! signatures, payer addresses or URLs with ids.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Tracer and meter instrumentation scope name.
pub const TRACER_NAME: &str = "tollway";
pub const METER_NAME: &str = "tollway";

// Gate-side spans (challenge, verify, settle, receipt signing).
pub const SPAN_CHALLENGE: &str = "tollway.challenge";
pub const SPAN_VERIFY: &str = "tollway.verify";
pub const SPAN_SETTLE: &str = "tollway.settle";
pub const SPAN_RECEIPT_SIGN: &str = "tollway.receipt.sign";

// Client-side spans (challenge parse, policy check, settle, retry).
pub const SPAN_CLIENT_CHALLENGE_PARSE: &str = "tollway.client.challenge_parse";
pub const SPAN_CLIENT_POLICY_CHECK: &str = "tollway.client.policy_check";
pub const SPAN_CLIENT_SETTLE: &str = "tollway.client.settle";
pub const SPAN_CLIENT_RETRY: &str = "tollway.client.retry";

// Metrics.
pub const METRIC_PAYMENTS: &str = "tollway.payments";
pub const METRIC_SETTLE_LATENCY: &str = "tollway.settle.latency";
pub const METRIC_BUDGET_REMAINING: &str = "tollway.budget.remaining";

// Prometheus counter names (packages/observability/src/prometheus.ts).
pub const PROM_PAYMENTS_TOTAL: &str = "tollway_payments_total";
pub const PROM_PAYMENT_AMOUNT_BASE_UNITS_TOTAL: &str = "tollway_payment_amount_base_units_total";
pub const PROM_PAYMENT_LATENCY_SECONDS: &str = "tollway_payment_latency_seconds";
pub const PROM_WEBHOOK_DELIVERIES_TOTAL: &str = "tollway_webhook_deliveries_total";
pub const PROM_WEBHOOK_DELIVERY_FAILURES_TOTAL: &str = "tollway_webhook_delivery_failures_total";

// Low-cardinality attribute keys.
pub const ATTR_OUTCOME: &str = "tollway.outcome";
pub const ATTR_MODEL: &str = "tollway.model";
pub const ATTR_ASSET: &str = "tollway.asset";
pub const ATTR_NETWORK: &str = "tollway.network";
pub const ATTR_METHOD: &str = "http.request.method";
pub const ATTR_STATUS: &str = "http.response.status_code";
pub const ATTR_ERROR_KIND: &str = "tollway.error.kind";

/// Payment outcomes the counter labels use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentOutcome {
    Settled,
    Failed,
    Skipped,
}

impl PaymentOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Settled => "settled",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// A span recorded by the in-memory exporter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanRecord {
    pub name: String,
    pub attributes: BTreeMap<String, String>,
}

/// A metric sample recorded by the in-memory exporter.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricRecord {
    pub name: String,
    pub attributes: BTreeMap<String, String>,
    pub value: f64,
}

/// In-memory exporter for tests: asserts names and attributes with no OTLP.
#[derive(Debug, Default, Clone)]
pub struct MemoryExporter {
    inner: Arc<Mutex<MemoryExporterState>>,
}

#[derive(Debug, Default)]
struct MemoryExporterState {
    spans: Vec<SpanRecord>,
    metrics: Vec<MetricRecord>,
}

impl MemoryExporter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_span(&self, name: &str, attributes: BTreeMap<String, String>) -> SpanGuard {
        SpanGuard {
            exporter: self.clone(),
            record: SpanRecord {
                name: name.to_string(),
                attributes,
            },
            finished: false,
        }
    }

    pub fn record_counter(&self, name: &str, attributes: BTreeMap<String, String>, value: f64) {
        self.inner.lock().unwrap().metrics.push(MetricRecord {
            name: name.to_string(),
            attributes,
            value,
        });
    }

    pub fn record_histogram(&self, name: &str, attributes: BTreeMap<String, String>, value: f64) {
        self.record_counter(name, attributes, value);
    }

    pub fn spans(&self) -> Vec<SpanRecord> {
        self.inner.lock().unwrap().spans.clone()
    }

    pub fn metrics(&self) -> Vec<MetricRecord> {
        self.inner.lock().unwrap().metrics.clone()
    }

    fn finish_span(&self, record: SpanRecord) {
        self.inner.lock().unwrap().spans.push(record);
    }
}

/// Guard that records a span when dropped.
pub struct SpanGuard {
    exporter: MemoryExporter,
    record: SpanRecord,
    finished: bool,
}

impl SpanGuard {
    pub fn set_attribute(&mut self, key: &str, value: impl Into<String>) {
        self.record.attributes.insert(key.to_string(), value.into());
    }
}

impl Drop for SpanGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.finished = true;
            self.exporter.finish_span(self.record.clone());
        }
    }
}

/// Records a payment metric: payments by outcome, settle latency, budget.
///
/// Attribute keys are low-cardinality only. Never pass payer addresses or
/// URLs with ids.
pub fn record_payment(
    exporter: &MemoryExporter,
    outcome: PaymentOutcome,
    model: &str,
    asset: &str,
    latency_seconds: f64,
) {
    let mut attrs = BTreeMap::new();
    attrs.insert(ATTR_OUTCOME.to_string(), outcome.as_str().to_string());
    attrs.insert(ATTR_MODEL.to_string(), model.to_string());
    attrs.insert(ATTR_ASSET.to_string(), asset.to_string());
    exporter.record_counter(METRIC_PAYMENTS, attrs.clone(), 1.0);
    exporter.record_histogram(METRIC_SETTLE_LATENCY, attrs, latency_seconds);
}

/// Records remaining budget as a gauge sample.
pub fn record_budget_remaining(exporter: &MemoryExporter, remaining: f64) {
    exporter.record_counter(METRIC_BUDGET_REMAINING, BTreeMap::new(), remaining);
}

/// Optional `tracing` instrumentation. When the `tracing` feature is off this
/// is a no-op so no telemetry dependency is required at runtime.
#[cfg(feature = "tracing")]
pub fn instrument_span(name: &str) -> tracing::Span {
    tracing::info_span!("tollway", name)
}

/// No-op stand-in when telemetry is not configured.
#[cfg(not(feature = "tracing"))]
pub fn instrument_span(_name: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_names_match_ts_and_python() {
        assert_eq!(SPAN_CHALLENGE, "tollway.challenge");
        assert_eq!(SPAN_VERIFY, "tollway.verify");
        assert_eq!(SPAN_SETTLE, "tollway.settle");
        assert_eq!(SPAN_RECEIPT_SIGN, "tollway.receipt.sign");
        assert_eq!(
            SPAN_CLIENT_CHALLENGE_PARSE,
            "tollway.client.challenge_parse"
        );
        assert_eq!(SPAN_CLIENT_POLICY_CHECK, "tollway.client.policy_check");
        assert_eq!(SPAN_CLIENT_SETTLE, "tollway.client.settle");
        assert_eq!(SPAN_CLIENT_RETRY, "tollway.client.retry");
    }

    #[test]
    fn metric_names_match_ts_and_python() {
        assert_eq!(METRIC_PAYMENTS, "tollway.payments");
        assert_eq!(METRIC_SETTLE_LATENCY, "tollway.settle.latency");
        assert_eq!(METRIC_BUDGET_REMAINING, "tollway.budget.remaining");
        assert_eq!(PROM_PAYMENTS_TOTAL, "tollway_payments_total");
    }

    #[test]
    fn memory_exporter_records_names_and_attributes() {
        let exporter = MemoryExporter::new();
        {
            let mut span = exporter.start_span(SPAN_SETTLE, BTreeMap::new());
            span.set_attribute(ATTR_OUTCOME, "settled");
            span.set_attribute(ATTR_NETWORK, "stellar");
        }
        record_payment(&exporter, PaymentOutcome::Settled, "exact", "USDC", 0.01);
        record_budget_remaining(&exporter, 500.0);

        let spans = exporter.spans();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].name, SPAN_SETTLE);
        assert_eq!(spans[0].attributes.get(ATTR_OUTCOME).unwrap(), "settled");
        assert!(spans[0]
            .attributes
            .keys()
            .all(|k| k.starts_with("tollway.") || k.starts_with("http.")));

        let metrics = exporter.metrics();
        assert!(metrics
            .iter()
            .any(|m| m.name == METRIC_PAYMENTS
                && m.attributes.get(ATTR_OUTCOME).unwrap() == "settled"));
        assert!(metrics.iter().any(|m| m.name == METRIC_SETTLE_LATENCY));
        assert!(metrics.iter().any(|m| m.name == METRIC_BUDGET_REMAINING));
    }

    #[test]
    fn no_telemetry_dependency_when_unconfigured() {
        instrument_span(SPAN_CHALLENGE);
    }
}
