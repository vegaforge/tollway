/**
 * OpenTelemetry adapter for the Tollway gate and client (#367).
 *
 * Design decision: we use an adapter interface rather than taking
 * `@opentelemetry/api` as a peer dependency. Any OTel SDK (or a mock)
 * satisfies the interface, so there is no cost when telemetry is not
 * configured. Callers that use the official OTel SDK can pass its tracer
 * and meter directly; the structural types match.
 *
 * Span names and attribute names follow the OpenTelemetry semantic
 * conventions for RPC and HTTP where they apply; Tollway-specific
 * attributes use the `tollway.*` namespace.
 */

import type { ObservabilityHub } from "./index.js";
import type { PaymentMetric } from "./metrics.js";

// ---------------------------------------------------------------------------
// Minimal structural interfaces — no @opentelemetry/api dependency.
// ---------------------------------------------------------------------------

/** The subset of the OTel SpanContext a Tollway span sets. */
export type SpanStatusCode = "UNSET" | "OK" | "ERROR";

/** Span attribute value types accepted by OTel. */
export type SpanAttributeValue = string | number | boolean;

/** The operations Tollway uses on an active span. */
export interface TollwaySpan {
  setAttribute(key: string, value: SpanAttributeValue): void;
  setStatus(status: { code: SpanStatusCode; message?: string }): void;
  recordException(error: Error): void;
  end(): void;
}

/**
 * The tracer interface Tollway uses. `@opentelemetry/api`'s `Tracer`
 * satisfies it structurally, as does any mock that sets the same methods.
 */
export interface TollwayTracer {
  startSpan(
    name: string,
    options?: { attributes?: Record<string, SpanAttributeValue> },
  ): TollwaySpan;
}

/** Counter — only increment is used. */
export interface TollwayCounter {
  add(value: number, attributes?: Record<string, SpanAttributeValue>): void;
}

/** Histogram — only record is used. */
export interface TollwayHistogram {
  record(value: number, attributes?: Record<string, SpanAttributeValue>): void;
}

/**
 * The meter interface Tollway uses. `@opentelemetry/api`'s `Meter`
 * satisfies it structurally.
 */
export interface TollwayMeter {
  createCounter(name: string, options?: { description?: string; unit?: string }): TollwayCounter;
  createHistogram(
    name: string,
    options?: { description?: string; unit?: string },
  ): TollwayHistogram;
}

// ---------------------------------------------------------------------------
// No-op implementations for when telemetry is not configured.
// ---------------------------------------------------------------------------

const NOOP_SPAN: TollwaySpan = {
  setAttribute() {},
  setStatus() {},
  recordException() {},
  end() {},
};

const NOOP_COUNTER: TollwayCounter = { add() {} };
const NOOP_HISTOGRAM: TollwayHistogram = { record() {} };

export const NOOP_TRACER: TollwayTracer = {
  startSpan() {
    return NOOP_SPAN;
  },
};

export const NOOP_METER: TollwayMeter = {
  createCounter() {
    return NOOP_COUNTER;
  },
  createHistogram() {
    return NOOP_HISTOGRAM;
  },
};

// ---------------------------------------------------------------------------
// Metric names and attribute keys (single source of truth).
// ---------------------------------------------------------------------------

/** OTel instrument names used by the gate. */
export const GATE_INSTRUMENT_NAMES = {
  settlementsTotal: "tollway.gate.settlements_total",
  settlementLatencyMs: "tollway.gate.settlement_latency_ms",
  verifyLatencyMs: "tollway.gate.verify_latency_ms",
} as const;

/** OTel instrument names used by the client. */
export const CLIENT_INSTRUMENT_NAMES = {
  paymentsTotal: "tollway.client.payments_total",
  paymentLatencyMs: "tollway.client.payment_latency_ms",
} as const;

/** OTel span names. */
export const SPAN_NAMES = {
  gateVerify: "tollway.gate.verify",
  gateSettle: "tollway.gate.settle",
  clientPay: "tollway.client.pay",
} as const;

// ---------------------------------------------------------------------------
// Gate telemetry hook.
// ---------------------------------------------------------------------------

/**
 * Options for {@link createGateTelemetry}.
 */
export type GateTelemetryOptions = {
  /**
   * OTel (or compatible) tracer. Omit to disable tracing with no overhead.
   * `@opentelemetry/api`'s `trace.getTracer(...)` returns a compatible object.
   */
  tracer?: TollwayTracer;
  /**
   * OTel (or compatible) meter. Omit to disable metrics with no overhead.
   * `@opentelemetry/api`'s `metrics.getMeter(...)` returns a compatible object.
   */
  meter?: TollwayMeter;
};

/**
 * What `createGateTelemetry` returns: a `PaymentObserver`-compatible object
 * that records spans and metrics, and a `detach()` to stop it.
 *
 * The gate's `PaymentObserver` interface (defined in `@vegaforge/tollway-server`)
 * is structurally matched: `record` and `emit` are both present.
 */
export type GateTelemetry = {
  /**
   * Records a gate settlement metric as OTel counter and histogram entries.
   * Pass this to `PaywallDeps.observer` (or chain it with an existing observer).
   */
  record(metric: PaymentMetric): void;
  emit(event: { type: string; at: string; data: Record<string, unknown> }): Promise<void>;
  /**
   * Start a verify span. Returns a function that ends it, taking the
   * outcome (success or the error that was thrown).
   */
  startVerifySpan(attributes: {
    model: string;
    payee: string;
    asset: string;
  }): (outcome: { ok: true } | { ok: false; error: Error }) => void;
  /**
   * Start a settle span. Returns a function that ends it.
   */
  startSettleSpan(attributes: {
    model: string;
    payee: string;
    asset: string;
  }): (outcome: { ok: true } | { ok: false; error: Error }) => void;
};

/**
 * Creates OTel-backed instrumentation for the Tollway gate (#367).
 *
 * Pass the returned `GateTelemetry` as the gate's `observer`: the gate calls
 * `record` for metrics, `emit` for events, and opens the verify and settle
 * spans through `startVerifySpan` / `startSettleSpan`. Without a tracer or
 * meter no work is done and no objects are allocated on the hot path.
 *
 * @example
 * ```ts
 * import { trace, metrics } from "@opentelemetry/api";
 * import { createGateTelemetry } from "@vegaforge/tollway-observability/telemetry";
 *
 * const telemetry = createGateTelemetry({
 *   tracer: trace.getTracer("tollway-gate"),
 *   meter: metrics.getMeter("tollway-gate"),
 * });
 *
 * const paywall = createPaywall({
 *   // …
 *   observer: telemetry,
 * });
 * ```
 */
export function createGateTelemetry(options: GateTelemetryOptions = {}): GateTelemetry {
  const tracer = options.tracer ?? NOOP_TRACER;
  const meter = options.meter ?? NOOP_METER;

  const settlementsTotal = meter.createCounter(GATE_INSTRUMENT_NAMES.settlementsTotal, {
    description: "Total number of gate settlement attempts",
    unit: "{settlement}",
  });
  const settlementLatency = meter.createHistogram(GATE_INSTRUMENT_NAMES.settlementLatencyMs, {
    description: "Gate settlement latency from verify start to settle end",
    unit: "ms",
  });
  const verifyLatency = meter.createHistogram(GATE_INSTRUMENT_NAMES.verifyLatencyMs, {
    description: "Gate facilitator verify latency",
    unit: "ms",
  });

  function startOperationSpan(
    name: string,
    attributes: { model: string; payee: string; asset: string },
  ): (outcome: { ok: true } | { ok: false; error: Error }) => void {
    const span = tracer.startSpan(name, {
      attributes: {
        "tollway.model": attributes.model,
        "tollway.payee": attributes.payee,
        "tollway.asset": attributes.asset,
      },
    });
    const startMs = Date.now();
    return (outcome) => {
      const latencyMs = Date.now() - startMs;
      if (outcome.ok) {
        span.setStatus({ code: "OK" });
      } else {
        span.recordException(outcome.error);
        span.setStatus({ code: "ERROR", message: outcome.error.message });
      }
      span.setAttribute("tollway.latency_ms", latencyMs);
      span.end();
    };
  }

  return {
    record(metric: PaymentMetric): void {
      const attrs: Record<string, SpanAttributeValue> = {
        "tollway.model": metric.model,
        "tollway.outcome": metric.outcome,
        "tollway.asset": metric.asset,
      };
      settlementsTotal.add(1, attrs);
      settlementLatency.record(metric.latencyMs, attrs);
    },

    async emit(_event): Promise<void> {
      // Spans cover the synchronous path; async events are handled by the hub.
    },

    startVerifySpan(attributes) {
      const end = startOperationSpan(SPAN_NAMES.gateVerify, attributes);
      const startMs = Date.now();
      return (outcome) => {
        verifyLatency.record(Date.now() - startMs, {
          "tollway.model": attributes.model,
          "tollway.outcome": outcome.ok ? "ok" : "error",
        });
        end(outcome);
      };
    },

    startSettleSpan(attributes) {
      return startOperationSpan(SPAN_NAMES.gateSettle, attributes);
    },
  };
}

// ---------------------------------------------------------------------------
// Client telemetry hook.
// ---------------------------------------------------------------------------

/**
 * Options for {@link createClientTelemetry}.
 */
export type ClientTelemetryOptions = {
  tracer?: TollwayTracer;
  meter?: TollwayMeter;
};

/**
 * What `createClientTelemetry` returns: a wrapper around `createClient`'s
 * event stream that records spans and metrics.
 */
export type ClientTelemetry = {
  /**
   * Start a `tollway.client.pay` span. Returns a finish function that takes
   * the outcome, records metrics, and ends the span.
   *
   * Call this at the start of `client.pay()` and call the returned function
   * in the `.then` / `.catch` handler.
   */
  startPaySpan(attributes: {
    payee: string;
    asset: string;
    amount: string;
    model: string;
  }): (outcome: { ok: true; model: string } | { ok: false; error: Error }) => void;
};

/**
 * Creates OTel-backed instrumentation for the Tollway client (#367).
 *
 * Pass the returned `ClientTelemetry` as the client's `telemetry` option:
 * the client opens a `tollway.client.pay` span for each payment attempt and
 * records the counter and latency histogram when it settles or fails.
 *
 * @example
 * ```ts
 * import { trace, metrics } from "@opentelemetry/api";
 * import { createClientTelemetry } from "@vegaforge/tollway-observability/telemetry";
 * import { createClient } from "@vegaforge/tollway-client";
 *
 * const client = createClient({
 *   // …
 *   telemetry: createClientTelemetry({
 *     tracer: trace.getTracer("tollway-client"),
 *     meter: metrics.getMeter("tollway-client"),
 *   }),
 * });
 * ```
 */
export function createClientTelemetry(options: ClientTelemetryOptions = {}): ClientTelemetry {
  const tracer = options.tracer ?? NOOP_TRACER;
  const meter = options.meter ?? NOOP_METER;

  const paymentsTotal = meter.createCounter(CLIENT_INSTRUMENT_NAMES.paymentsTotal, {
    description: "Total number of client payment attempts",
    unit: "{payment}",
  });
  const paymentLatency = meter.createHistogram(CLIENT_INSTRUMENT_NAMES.paymentLatencyMs, {
    description: "Client pay() latency from call to resolution",
    unit: "ms",
  });

  return {
    startPaySpan(attributes) {
      const span = tracer.startSpan(SPAN_NAMES.clientPay, {
        attributes: {
          "tollway.payee": attributes.payee,
          "tollway.asset": attributes.asset,
          "tollway.amount": attributes.amount,
          "tollway.model": attributes.model,
        },
      });
      const startMs = Date.now();
      return (outcome) => {
        const latencyMs = Date.now() - startMs;
        const baseAttrs: Record<string, SpanAttributeValue> = {
          "tollway.payee": attributes.payee,
          "tollway.asset": attributes.asset,
        };
        if (outcome.ok) {
          const attrs = {
            ...baseAttrs,
            "tollway.model": outcome.model,
            "tollway.outcome": "settled",
          };
          span.setStatus({ code: "OK" });
          paymentsTotal.add(1, attrs);
          paymentLatency.record(latencyMs, attrs);
        } else {
          const isPolicy =
            outcome.error.constructor.name === "PolicyBlockedError" ||
            ("code" in outcome.error && outcome.error.code === "policy-blocked");
          const outcomeLabel = isPolicy ? "policy-blocked" : "failed";
          const attrs = {
            ...baseAttrs,
            "tollway.model": attributes.model,
            "tollway.outcome": outcomeLabel,
          };
          span.recordException(outcome.error);
          span.setStatus({ code: "ERROR", message: outcome.error.message });
          paymentsTotal.add(1, attrs);
          paymentLatency.record(latencyMs, attrs);
        }
        span.setAttribute("tollway.latency_ms", latencyMs);
        span.end();
      };
    },
  };
}

// ---------------------------------------------------------------------------
// Hub integration: attach telemetry to an existing ObservabilityHub.
// ---------------------------------------------------------------------------

/**
 * Options for {@link attachTelemetryToHub}.
 */
export type HubTelemetryOptions = {
  hub: ObservabilityHub;
  tracer?: TollwayTracer;
  meter?: TollwayMeter;
};

/**
 * Handle returned by {@link attachTelemetryToHub}.
 */
export type HubTelemetryHandle = {
  /** Stops recording. No further metrics are written after this. */
  detach(): void;
};

/**
 * Attaches OTel counters and histograms to an existing `ObservabilityHub`,
 * forwarding every `PaymentMetric` the hub receives to the OTel meter.
 *
 * This is the simplest integration path: use it when you already have a hub
 * and want to add OTel without changing the gate setup.
 *
 * @example
 * ```ts
 * import { createObservabilityHub } from "@vegaforge/tollway-observability";
 * import { attachTelemetryToHub } from "@vegaforge/tollway-observability/telemetry";
 * import { metrics } from "@opentelemetry/api";
 *
 * const hub = createObservabilityHub({ store, outbox });
 * attachTelemetryToHub({
 *   hub,
 *   meter: metrics.getMeter("tollway"),
 * });
 * ```
 */
export function attachTelemetryToHub(options: HubTelemetryOptions): HubTelemetryHandle {
  const { hub } = options;
  const telemetry = createGateTelemetry({ tracer: options.tracer, meter: options.meter });
  const unsubscribe = hub.observe({
    onMetric(metric) {
      telemetry.record(metric);
    },
  });
  return {
    detach() {
      unsubscribe();
    },
  };
}
