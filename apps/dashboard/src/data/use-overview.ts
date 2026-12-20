"use client";

import { useCallback, useEffect, useRef, useState } from "react";

import { fetchOverview, type OverviewSnapshot } from "./overview";
import {
  createHandlerMap,
  registerSseHandler,
  type StreamStatus,
  useEventStream,
} from "./use-event-stream";

/** The states the Overview renders. Each maps to one surface on the page. */
export type UseOverviewState =
  | { status: "loading" }
  | { status: "error"; error: Error }
  | { status: "ready"; snapshot: OverviewSnapshot; stream?: StreamStatus };

/** Stream events that change a figure the Overview shows. */
const OVERVIEW_EVENTS = ["receipt.created", "channel.opened", "channel.closed"] as const;

/**
 * Subscribes the Overview to its data source and keeps it live (#358).
 *
 * Spend, outcomes and channel figures are summaries the service computes, so
 * a stream event refetches the snapshot rather than patching totals in the
 * browser. Events that arrive in one batch refetch once, and the current
 * figures stay on screen until the new snapshot arrives. A `reset` refetches
 * too.
 */
export function useOverview(): UseOverviewState {
  const [state, setState] = useState<UseOverviewState>({ status: "loading" });
  // Bumped to refetch in the background.
  const [reloads, setReloads] = useState(0);
  const handlersRef = useRef(createHandlerMap());

  useEffect(() => {
    let cancelled = false;
    // `reloads` is read so a bump refetches; the value itself is not needed.
    void reloads;

    fetchOverview()
      .then((snapshot) => {
        if (cancelled) return;
        setState((prev) => ({
          status: "ready",
          snapshot,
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
  }, [reloads]);

  const reload = useCallback(() => setReloads((n) => n + 1), []);

  useEffect(() => {
    const unsubscribers = OVERVIEW_EVENTS.map((type) =>
      registerSseHandler(handlersRef, type, reload),
    );
    return () => {
      for (const unsubscribe of unsubscribers) unsubscribe();
    };
  }, [reload]);

  const streamStatus = useEventStream({
    handlersRef,
    types: [...OVERVIEW_EVENTS],
    onReset: reload,
  });

  useEffect(() => {
    setState((prev) => (prev.status === "ready" ? { ...prev, stream: streamStatus } : prev));
  }, [streamStatus]);

  if (state.status === "ready" && state.stream === undefined) {
    return { ...state, stream: streamStatus };
  }
  return state;
}
