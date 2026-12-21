/**
 * Bridges client budget warnings and adaptive anomaly detections to an
 * observability hub (#364, #296).
 *
 * The hub is passed as a structural type so the client keeps its core-only
 * dependency rule. Delivery runs off the `pay()` result: the client's event
 * emitter is synchronous, and a rejected hub call is reported, never left
 * unhandled and never allowed to fail a payment that already settled.
 */

import type { TollwayClient } from "./index.js";

/** The part of an observability hub this bridge needs. */
export type BudgetWarningSink = {
  emit(event: { type: "budget.warning"; at: string; data: Record<string, unknown> }): unknown;
  emit(event: { type: "anomaly.detected"; at: string; data: Record<string, unknown> }): unknown;
  emit(event: {
    type: "budget.warning" | "anomaly.detected";
    at: string;
    data: Record<string, unknown>;
  }): unknown;
};

/** How the bridge identifies the agent and reports delivery failures. */
export type ObservabilityBridgeOptions = {
  /** Identifies the agent in the webhook payload. */
  agentId: string;
  /** Clock for the event timestamp. Defaults to `Date.now`. */
  now?: () => number;
  /** Where delivery failures go. Defaults to `console.warn`. */
  onError?: (error: Error) => void;
};

/** Handle returned by {@link connectClientToObservability}. */
export type ObservabilityBridge = {
  /** Stops forwarding further events. Handlers already running are untouched. */
  close(): void;
};

/**
 * Forwards `budget:warning` and `anomaly:detected` client events to the
 * observability hub as `budget.warning` and `anomaly.detected` webhook
 * events (#364, #296).
 */
export function connectClientToObservability(
  client: Pick<TollwayClient, "on">,
  sink: BudgetWarningSink,
  options: ObservabilityBridgeOptions,
): ObservabilityBridge {
  let closed = false;
  const report = (cause: unknown): void => {
    const error = cause instanceof Error ? cause : new Error(String(cause));
    if (options.onError) options.onError(error);
    else console.warn("tollway-client: observability delivery failed", error);
  };

  client.on((event) => {
    if (closed) return;
    const at = new Date((options.now ?? Date.now)()).toISOString();

    if (event.type === "budget:warning") {
      const data: Record<string, unknown> = {
        agentId: options.agentId,
        rule: event.rule,
        usedAmount: event.used,
        limitAmount: event.limit,
        asset: event.asset,
        at,
        thresholdBps: event.thresholdBps,
        remainingAmount: event.remaining,
        resource: event.resource,
        periodId: event.periodId,
        payee: event.payee,
      };
      try {
        void Promise.resolve(sink.emit({ type: "budget.warning", at, data })).catch(report);
      } catch (cause) {
        report(cause);
      }
      return;
    }

    if (event.type === "anomaly:detected") {
      const data: Record<string, unknown> = {
        agentId: options.agentId,
        resource: event.resource,
        payee: event.payee,
        asset: event.asset,
        amount: event.amount,
        detail: event.detail,
        at,
      };
      try {
        void Promise.resolve(sink.emit({ type: "anomaly.detected", at, data })).catch(report);
      } catch (cause) {
        report(cause);
      }
    }
  });

  return {
    close() {
      closed = true;
    },
  };
}
