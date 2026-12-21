/**
 * Tests for the OpenTelemetry adapter (#367).
 *
 * Uses in-memory stub implementations of TollwayTracer and TollwayMeter so
 * the tests run without any @opentelemetry/api dependency. The in-memory
 * exporter pattern verifies that spans are opened and closed with the right
 * attributes and that counters and histograms are incremented correctly.
 */

import { describe, expect, it } from "vitest";
import { createObservabilityHub } from "./index.js";
import { createMemoryMetricsStore } from "./memory-metrics-store.js";
import type { PaymentMetric } from "./metrics.js";
import type {
  TollwayCounter,
  TollwayHistogram,
  TollwayMeter,
  TollwaySpan,
  TollwayTracer,
} from "./telemetry.js";
import {
  attachTelemetryToHub,
  createClientTelemetry,
  createGateTelemetry,
  NOOP_METER,
  NOOP_TRACER,
  SPAN_NAMES,
} from "./telemetry.js";

// ---------------------------------------------------------------------------
// In-memory OTel stubs.
// ---------------------------------------------------------------------------

type RecordedSpan = {
  name: string;
  attributes: Record<string, string | number | boolean>;
  status?: { code: string; message?: string };
  ended: boolean;
  exceptionMessages: string[];
};

function makeMemoryTracer(): { tracer: TollwayTracer; spans: RecordedSpan[] } {
  const spans: RecordedSpan[] = [];
  const tracer: TollwayTracer = {
    startSpan(name, options) {
      const span: RecordedSpan = {
        name,
        attributes: { ...(options?.attributes ?? {}) },
        ended: false,
        exceptionMessages: [],
      };
      spans.push(span);
      const otelSpan: TollwaySpan = {
        setAttribute(k, v) {
          span.attributes[k] = v;
        },
        setStatus(s) {
          span.status = s;
        },
        recordException(err) {
          span.exceptionMessages.push(err.message);
        },
        end() {
          span.ended = true;
        },
      };
      return otelSpan;
    },
  };
  return { tracer, spans };
}

type CounterEntry = { value: number; attributes: Record<string, string | number | boolean> };
type HistogramEntry = { value: number; attributes: Record<string, string | number | boolean> };

function makeMemoryMeter(): {
  meter: TollwayMeter;
  counters: Record<string, CounterEntry[]>;
  histograms: Record<string, HistogramEntry[]>;
} {
  const counters: Record<string, CounterEntry[]> = {};
  const histograms: Record<string, HistogramEntry[]> = {};

  const meter: TollwayMeter = {
    createCounter(name) {
      counters[name] = [];
      const counter: TollwayCounter = {
        add(value, attributes = {}) {
          const entries = counters[name] ?? [];
          entries.push({ value, attributes });
          counters[name] = entries;
        },
      };
      return counter;
    },
    createHistogram(name) {
      histograms[name] = [];
      const histogram: TollwayHistogram = {
        record(value, attributes = {}) {
          const entries = histograms[name] ?? [];
          entries.push({ value, attributes });
          histograms[name] = entries;
        },
      };
      return histogram;
    },
  };

  return { meter, counters, histograms };
}

// ---------------------------------------------------------------------------
// No-op stubs pass the type checks.
// ---------------------------------------------------------------------------

describe("NOOP_TRACER and NOOP_METER", () => {
  it("NOOP_TRACER.startSpan returns a span that can be used without throwing", () => {
    const span = NOOP_TRACER.startSpan("test");
    span.setAttribute("key", "value");
    span.setStatus({ code: "OK" });
    span.recordException(new Error("oops"));
    span.end();
  });

  it("NOOP_METER instruments do not throw", () => {
    const counter = NOOP_METER.createCounter("c");
    const histogram = NOOP_METER.createHistogram("h");
    counter.add(1, { key: "val" });
    histogram.record(42);
  });
});

// ---------------------------------------------------------------------------
// Gate telemetry.
// ---------------------------------------------------------------------------

describe("createGateTelemetry", () => {
  it("records a settled metric as a counter increment and histogram entry", () => {
    const { meter, counters, histograms } = makeMemoryMeter();
    const telemetry = createGateTelemetry({ meter });

    const metric: PaymentMetric = {
      payer: "GPAYER",
      payee: "GPAYEE",
      model: "x402",
      amount: "1000",
      asset: "USDC:GA5Z",
      latencyMs: 120,
      outcome: "settled",
      at: new Date().toISOString(),
    };

    telemetry.record(metric);

    const settlements = counters["tollway.gate.settlements_total"] ?? [];
    expect(settlements).toHaveLength(1);
    expect(settlements[0]?.attributes["tollway.outcome"]).toBe("settled");
    expect(settlements[0]?.attributes["tollway.model"]).toBe("x402");

    const latencies = histograms["tollway.gate.settlement_latency_ms"] ?? [];
    expect(latencies).toHaveLength(1);
    expect(latencies[0]?.value).toBe(120);
  });

  it("records a failed metric as a counter increment", () => {
    const { meter, counters } = makeMemoryMeter();
    const telemetry = createGateTelemetry({ meter });

    const metric: PaymentMetric = {
      payer: "",
      payee: "GPAYEE",
      model: "x402",
      amount: "1000",
      asset: "USDC:GA5Z",
      latencyMs: 50,
      outcome: "failed",
      at: new Date().toISOString(),
    };
    telemetry.record(metric);

    const settlements = counters["tollway.gate.settlements_total"] ?? [];
    expect(settlements[0]?.attributes["tollway.outcome"]).toBe("failed");
  });

  it("startVerifySpan creates a span with the right name and ends it on success", () => {
    const { tracer, spans } = makeMemoryTracer();
    const telemetry = createGateTelemetry({ tracer });

    const end = telemetry.startVerifySpan({ model: "x402", payee: "GPAYEE", asset: "USDC:GA5Z" });
    expect(spans).toHaveLength(1);
    expect(spans[0]?.name).toBe(SPAN_NAMES.gateVerify);
    expect(spans[0]?.ended).toBe(false);

    end({ ok: true });
    expect(spans[0]?.ended).toBe(true);
    expect(spans[0]?.status?.code).toBe("OK");
  });

  it("startVerifySpan records an exception and sets ERROR status on failure", () => {
    const { tracer, spans } = makeMemoryTracer();
    const telemetry = createGateTelemetry({ tracer });

    const end = telemetry.startVerifySpan({ model: "x402", payee: "GPAYEE", asset: "USDC:GA5Z" });
    end({ ok: false, error: new Error("facilitator timeout") });

    expect(spans[0]?.status?.code).toBe("ERROR");
    expect(spans[0]?.exceptionMessages).toContain("facilitator timeout");
    expect(spans[0]?.ended).toBe(true);
  });

  it("startSettleSpan creates a span with the right name", () => {
    const { tracer, spans } = makeMemoryTracer();
    const telemetry = createGateTelemetry({ tracer });

    const end = telemetry.startSettleSpan({ model: "x402", payee: "GPAYEE", asset: "USDC:GA5Z" });
    expect(spans[0]?.name).toBe(SPAN_NAMES.gateSettle);
    end({ ok: true });
    expect(spans[0]?.ended).toBe(true);
  });

  it("produces no spans or counters when no tracer or meter is provided", () => {
    const telemetry = createGateTelemetry();
    // No-op span: none of these throw.
    const end = telemetry.startVerifySpan({ model: "x402", payee: "P", asset: "USDC:GA5Z" });
    end({ ok: true });
    telemetry.record({
      payer: "",
      payee: "P",
      model: "x402",
      amount: "0",
      asset: "USDC:GA5Z",
      latencyMs: 1,
      outcome: "settled",
      at: new Date().toISOString(),
    });
  });
});

// ---------------------------------------------------------------------------
// Client telemetry.
// ---------------------------------------------------------------------------

describe("createClientTelemetry", () => {
  it("records a successful payment as a counter increment and histogram entry", () => {
    const { meter, counters, histograms } = makeMemoryMeter();
    const tel = createClientTelemetry({ meter });

    const finish = tel.startPaySpan({
      payee: "GPAYEE",
      asset: "USDC:GA5Z",
      amount: "500",
      model: "x402",
    });
    finish({ ok: true, model: "x402" });

    const payments = counters["tollway.client.payments_total"] ?? [];
    expect(payments).toHaveLength(1);
    expect(payments[0]?.attributes["tollway.outcome"]).toBe("settled");

    const latencies = histograms["tollway.client.payment_latency_ms"] ?? [];
    expect(latencies).toHaveLength(1);
    expect(latencies[0]?.value).toBeGreaterThanOrEqual(0);
  });

  it("records a failed payment with outcome=failed", () => {
    const { meter, counters } = makeMemoryMeter();
    const tel = createClientTelemetry({ meter });

    const finish = tel.startPaySpan({
      payee: "GPAYEE",
      asset: "USDC:GA5Z",
      amount: "500",
      model: "x402",
    });
    finish({ ok: false, error: new Error("network error") });

    const payments = counters["tollway.client.payments_total"] ?? [];
    expect(payments[0]?.attributes["tollway.outcome"]).toBe("failed");
  });

  it("sets outcome=policy-blocked for a PolicyBlockedError", () => {
    const { meter, counters } = makeMemoryMeter();
    const tel = createClientTelemetry({ meter });

    const finish = tel.startPaySpan({
      payee: "GPAYEE",
      asset: "USDC:GA5Z",
      amount: "500",
      model: "x402",
    });

    // Simulate a PolicyBlockedError (duck-typed via code property).
    const policyError = Object.assign(new Error("budget blocked"), { code: "policy-blocked" });
    finish({ ok: false, error: policyError });

    const payments = counters["tollway.client.payments_total"] ?? [];
    expect(payments[0]?.attributes["tollway.outcome"]).toBe("policy-blocked");
  });

  it("creates a span with the right name", () => {
    const { tracer, spans } = makeMemoryTracer();
    const tel = createClientTelemetry({ tracer });

    const finish = tel.startPaySpan({
      payee: "GPAYEE",
      asset: "USDC:GA5Z",
      amount: "500",
      model: "x402",
    });
    expect(spans[0]?.name).toBe(SPAN_NAMES.clientPay);
    finish({ ok: true, model: "x402" });
    expect(spans[0]?.ended).toBe(true);
  });
});

// ---------------------------------------------------------------------------
// Hub integration.
// ---------------------------------------------------------------------------

describe("attachTelemetryToHub", () => {
  it("forwards hub metrics to the OTel meter", () => {
    const { meter, counters } = makeMemoryMeter();
    const store = createMemoryMetricsStore();
    const hub = createObservabilityHub({ store, onStoreError: () => {} });

    attachTelemetryToHub({ hub, meter });

    hub.record({
      payer: "GPAYER",
      payee: "GPAYEE",
      model: "x402",
      amount: "1000",
      asset: "USDC:GA5Z",
      latencyMs: 100,
      outcome: "settled",
      at: new Date().toISOString(),
    });

    const settlements = counters["tollway.gate.settlements_total"] ?? [];
    expect(settlements).toHaveLength(1);
    expect(settlements[0]?.attributes["tollway.outcome"]).toBe("settled");
  });

  it("stops forwarding after detach()", () => {
    const { meter, counters } = makeMemoryMeter();
    const store = createMemoryMetricsStore();
    const hub = createObservabilityHub({ store, onStoreError: () => {} });

    const handle = attachTelemetryToHub({ hub, meter });
    handle.detach();

    hub.record({
      payer: "GPAYER",
      payee: "GPAYEE",
      model: "x402",
      amount: "1000",
      asset: "USDC:GA5Z",
      latencyMs: 100,
      outcome: "settled",
      at: new Date().toISOString(),
    });

    const settlements = counters["tollway.gate.settlements_total"] ?? [];
    expect(settlements).toHaveLength(0);
  });
});
