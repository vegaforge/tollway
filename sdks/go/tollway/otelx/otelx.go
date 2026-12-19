// Package otelx names the OpenTelemetry instruments the gate and
// client emit. The names match the TypeScript @tollway/otel package
// exactly so dashboards work across SDKs.
package otelx

// Instrument names. Metric names use dot-separated namespaces so the
// Prometheus exporter turns them into tollway_gate_requests, etc.
const (
	MetricGateRequests    = "tollway.gate.requests"
	MetricGateLatencyMS   = "tollway.gate.latency_ms"
	MetricGateChallenges  = "tollway.gate.challenges"
	MetricGateReceipts    = "tollway.gate.receipts_issued"
	MetricClientSettles   = "tollway.client.settles"
	MetricClientReceipts  = "tollway.client.receipts_verified"
	MetricClientRetries   = "tollway.client.retries"
	MetricReconcileDrifts = "tollway.reconcile.drifts"
)

// Tracer names.
const (
	TracerGate      = "tollway/gate"
	TracerClient    = "tollway/client"
	TracerReconcile = "tollway/reconcile"
)

// Attribute keys. These match the TS package's keys bit-for-bit.
const (
	AttrNetwork    = "tollway.network"
	AttrChannelID  = "tollway.channel.id"
	AttrReceiptID  = "tollway.receipt.id"
	AttrPricePath  = "tollway.price.path"
	AttrPriceAsset = "tollway.price.asset"
	AttrDriftKind  = "tollway.drift.kind"
)
