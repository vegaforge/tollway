"use client";

import { useCallback, useEffect, useRef, useState } from "react";

import {
  type AnomalyEvent,
  type AnomalyPage,
  type AnomalyQuery,
  anomalyFromBudgetWarning,
  fetchAnomalies,
  matchesAnomalyQuery,
} from "./anomalies";
import {
  createHandlerMap,
  registerSseHandler,
  type StreamStatus,
  useEventStream,
} from "./use-event-stream";

/** The most rows the first page holds once live events are prepended to it. */
export const MAX_LIVE_ANOMALY_ROWS = 200;

/** The states the anomalies feed and the Overview strip render. */
export type UseAnomaliesState =
  | { status: "loading" }
  | { status: "error"; error: Error }
  | { status: "ready"; page: AnomalyPage; stream?: StreamStatus };

/**
 * Loads one page of the feed for `query`. It loads again when a filter or the
 * cursor changes, so the view moves between pages by changing the cursor.
 *
 * On the first page the feed also updates live from the event stream (#358):
 *
 * - `budget.warning` carries everything a feed row needs, so a matching
 *   warning is prepended, newest first. A warning already on the page, for
 *   example one replayed after a reconnect, is not added twice.
 * - `anomaly.detected` carries a type and a detail but not the amounts a
 *   spend-spike row shows, so it refetches the page instead of guessing them.
 *   A burst of events arrives in one batch and refetches once.
 * - `reset` refetches the page and drops what the stream added. Any other
 *   refetch keeps the prepended warnings the page does not include.
 *
 * Later pages ignore the stream, so the rows a user is paging through never
 * move.
 */
export function useAnomalies(query: AnomalyQuery): UseAnomaliesState {
  const { kind, severity, counterparty, agentId, cursor, limit } = query;
  const [state, setState] = useState<UseAnomaliesState>({ status: "loading" });
  // Bumped to refetch the current page in the background.
  const [reloads, setReloads] = useState(0);
  const handlersRef = useRef(createHandlerMap());
  const isFirstPage = cursor === undefined || cursor === null;

  // A changed filter or cursor shows the skeleton; a background refetch of
  // the same page keeps the rows on screen until the new page arrives.
  const queryKey = JSON.stringify([kind, severity, counterparty, agentId, cursor, limit]);
  const loadedKey = useRef<string | null>(null);
  // Rows the stream prepended to this page, newest first.
  const liveRows = useRef<AnomalyEvent[]>([]);

  useEffect(() => {
    let cancelled = false;
    // `reloads` is read so a bump refetches; the value itself is not needed.
    void reloads;
    if (loadedKey.current !== queryKey) {
      loadedKey.current = queryKey;
      liveRows.current = [];
      setState({ status: "loading" });
    }

    fetchAnomalies({ kind, severity, counterparty, agentId, cursor, limit })
      .then((page) => {
        if (cancelled) return;
        const fetched = new Set(page.events.map((event) => event.id));
        const extra = liveRows.current.filter((row) => !fetched.has(row.id));
        const events = [...extra, ...page.events].slice(0, MAX_LIVE_ANOMALY_ROWS);
        setState((prev) => ({
          status: "ready",
          page: { ...page, events },
          stream: prev.status === "ready" ? prev.stream : undefined,
        }));
      })
      .catch((err: unknown) => {
        if (cancelled) return;
        setState({
          status: "error",
          error: err instanceof Error ? err : new Error(String(err)),
        });
      });

    return () => {
      cancelled = true;
    };
  }, [queryKey, kind, severity, counterparty, agentId, cursor, limit, reloads]);

  const reload = useCallback(() => setReloads((n) => n + 1), []);
  const reset = useCallback(() => {
    liveRows.current = [];
    reload();
  }, [reload]);

  useEffect(() => {
    if (!isFirstPage) return;
    const filters = { kind, severity, counterparty, agentId };

    const offWarning = registerSseHandler(handlersRef, "budget.warning", (event) => {
      const row = anomalyFromBudgetWarning(event.data);
      if (!matchesAnomalyQuery(row, filters)) return;
      if (liveRows.current.some((existing) => existing.id === row.id)) return;
      liveRows.current = [row, ...liveRows.current].slice(0, MAX_LIVE_ANOMALY_ROWS);
      setState((prev) => {
        if (prev.status !== "ready") return prev;
        if (prev.page.events.some((existing) => existing.id === row.id)) return prev;
        const events = [row, ...prev.page.events].slice(0, MAX_LIVE_ANOMALY_ROWS);
        return { ...prev, page: { ...prev.page, events } };
      });
    });

    const offAnomaly = registerSseHandler(handlersRef, "anomaly.detected", (event) => {
      if (agentId !== undefined && event.data.agentId !== agentId) return;
      reload();
    });

    return () => {
      offWarning();
      offAnomaly();
    };
  }, [isFirstPage, kind, severity, counterparty, agentId, reload]);

  const streamStatus = useEventStream({
    handlersRef,
    types: ["anomaly.detected", "budget.warning"],
    onReset: reset,
  });

  useEffect(() => {
    setState((prev) => (prev.status === "ready" ? { ...prev, stream: streamStatus } : prev));
  }, [streamStatus]);

  if (state.status === "ready" && state.stream === undefined) {
    return { ...state, stream: streamStatus };
  }
  return state;
}
