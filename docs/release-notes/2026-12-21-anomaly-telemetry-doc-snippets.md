---
date: 2026-12-21
feature: adaptive anomaly follow-ups, OpenTelemetry adapter, and doc snippet checks
scope: feat
packages:
  [
    "@vegaforge/tollway-core",
    "@vegaforge/tollway-client",
    "@vegaforge/tollway-server",
    "@vegaforge/tollway-observability",
  ]
scenario-impact: none
---

# Adaptive anomaly follow-ups, OpenTelemetry adapter, and doc snippet checks

This change advances three follow-up issues:

- Adaptive anomaly detection (#296): the policy engine validates the adaptive
  config at construction, so a bad smoothing, sensitivity, or growth cap fails
  at startup. The client emits `anomaly:detected` when the adaptive rule
  blocks a payment and the observability bridge forwards it as the
  `anomaly.detected` webhook event. `policy.mdx` now documents the ramp-cap,
  warm-up, in-process state, and startup-failure limitations. Persisting the
  baseline across processes remains open in #296.
- OpenTelemetry adapter (#367): new
  `@vegaforge/tollway-observability/telemetry` entry point with structural
  tracer and meter interfaces, no `@opentelemetry/api` dependency, and no-op
  defaults. `createGateTelemetry` records gate verify and settle spans,
  settlement counters, and latency histograms when passed as the gate's
  `observer`; `createClientTelemetry` records the client pay span, payment
  counter, and latency histogram when passed as the client's `telemetry`
  option. `attachTelemetryToHub` attaches the metrics to an existing
  `ObservabilityHub`.
- Doc snippet checker (#372): `scripts/check-doc-snippets.ts` extracts
  TypeScript and JavaScript fences from the README and hand-written docs,
  type-checks them with the TypeScript compiler API (no `child_process`), and
  runs blocks marked `snippet:run`. Partial examples are marked
  `snippet:no-check`; `snippet:no-run` marks type-check-only examples. The
  check runs in preflight and CI and reports the source file and line on
  failure.

Pull request: <https://github.com/vegaforge/tollway/pull/595>.
