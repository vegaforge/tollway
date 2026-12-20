/**
 * #358: the anomalies feed updates live from the event stream. Restores the
 * stream tests #304's useAnomalies had (prepend, dedup, agent filter, reset,
 * burst coalescing, schema validation) against the paged feed from #343.
 */

import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeEventSource } from "@/test/fake-event-source";
import type { AnomalyQuery } from "./anomalies";

vi.hoisted(() => {
  process.env.NEXT_PUBLIC_LIVE_UPDATES = "true";
});

const fetchAnomaliesMock = vi.hoisted(() => vi.fn());
vi.mock("./anomalies", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./anomalies")>();
  return { ...actual, fetchAnomalies: fetchAnomaliesMock };
});

const { fetchAnomalies: realFetchAnomalies } =
  await vi.importActual<typeof import("./anomalies")>("./anomalies");
const { useAnomalies } = await import("./use-anomalies");

const AGENT = "agent-research-01";

function warning(overrides: Record<string, unknown> = {}) {
  return {
    agentId: AGENT,
    rule: "budget",
    usedAmount: "4500000000",
    limitAmount: "5000000000",
    asset: "USDC",
    at: "2026-12-01T00:00:00.000Z",
    thresholdBps: 9000,
    ...overrides,
  };
}

function anomaly(id: string, agentId = AGENT) {
  return {
    id,
    type: "spend-spike",
    agentId,
    detail: "spend above threshold",
    at: "2026-12-01T00:00:00.000Z",
  };
}

/** Animation frames queued by the stream, flushed when a test chooses. */
let frames: FrameRequestCallback[] = [];
function flushFrames() {
  const pending = frames;
  frames = [];
  for (const frame of pending) frame(0);
}

beforeEach(() => {
  FakeEventSource.reset();
  frames = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
    frames.push(cb);
    return frames.length;
  });
  fetchAnomaliesMock.mockReset();
  fetchAnomaliesMock.mockImplementation(realFetchAnomalies);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

/** Emits events on the stream and flushes them in one frame, as one burst. */
function burst(...events: Array<[string, unknown, string?]>) {
  act(() => {
    for (const [type, data, id] of events) FakeEventSource.latest().emit(type, data, id ?? "");
    flushFrames();
  });
}

async function readyFeed(query: AnomalyQuery = { limit: 10 }) {
  const hook = renderHook(() => useAnomalies(query));
  await waitFor(() => expect(hook.result.current.status).toBe("ready"));
  return hook;
}

function events(state: ReturnType<typeof useAnomalies>) {
  if (state.status !== "ready") throw new Error(`feed is ${state.status}`);
  return state.page.events;
}

describe("useAnomalies live budget warnings", () => {
  it("prepends a budget.warning as the newest row", async () => {
    const { result } = await readyFeed();
    const before = events(result.current).length;

    burst(["budget.warning", warning(), "1"]);

    const rows = events(result.current);
    expect(rows).toHaveLength(before + 1);
    expect(rows[0]).toMatchObject({
      kind: "budget-warning",
      agentId: AGENT,
      used: "4500000000",
      limit: "5000000000",
      thresholdBasisPoints: 9000,
    });
  });

  it("keeps the newest live warning first", async () => {
    const { result } = await readyFeed();
    burst(["budget.warning", warning({ at: "2026-12-01T00:00:00.000Z" }), "1"]);
    burst(["budget.warning", warning({ at: "2026-12-01T01:00:00.000Z" }), "2"]);
    expect(
      events(result.current)
        .slice(0, 2)
        .map((row) => row.at),
    ).toEqual(["2026-12-01T01:00:00.000Z", "2026-12-01T00:00:00.000Z"]);
  });

  it("does not add the same warning twice, even when it is replayed with a new stream id", async () => {
    const { result } = await readyFeed();
    const before = events(result.current).length;
    burst(["budget.warning", warning(), "1"], ["budget.warning", warning(), "1"]);
    burst(["budget.warning", warning(), "7"]);
    expect(events(result.current)).toHaveLength(before + 1);
  });

  it("leaves the warning line unset when the stream does not report it", async () => {
    const { result } = await readyFeed();
    const { thresholdBps: _omitted, ...withoutLine } = warning();
    burst(["budget.warning", withoutLine, "1"]);
    expect(events(result.current)[0]).toMatchObject({ thresholdBasisPoints: null });
  });

  it("only prepends warnings for the filtered agent", async () => {
    const { result } = await readyFeed({ agentId: AGENT, limit: 10 });
    const before = events(result.current).length;

    burst(["budget.warning", warning({ agentId: "someone-else" }), "1"]);
    expect(events(result.current)).toHaveLength(before);

    burst(["budget.warning", warning(), "2"]);
    expect(events(result.current)).toHaveLength(before + 1);
    expect(events(result.current).every((row) => row.agentId === AGENT)).toBe(true);
  });

  it("respects the kind and severity filters", async () => {
    const policyOnly = await readyFeed({ kind: "policy-stop", limit: 10 });
    const before = events(policyOnly.result.current).length;
    burst(["budget.warning", warning(), "1"]);
    expect(events(policyOnly.result.current)).toHaveLength(before);
    policyOnly.unmount();

    const highOnly = await readyFeed({ severity: "high", limit: 10 });
    const highBefore = events(highOnly.result.current).length;
    burst(["budget.warning", warning(), "2"]);
    expect(events(highOnly.result.current)).toHaveLength(highBefore);
  });
});

describe("useAnomalies live anomaly.detected", () => {
  it("refetches the first page in the background, without the skeleton", async () => {
    const { result } = await readyFeed();
    expect(fetchAnomaliesMock).toHaveBeenCalledTimes(1);

    const seen: string[] = [];
    burst(["anomaly.detected", anomaly("a1"), "1"]);
    seen.push(result.current.status);

    await waitFor(() => expect(fetchAnomaliesMock).toHaveBeenCalledTimes(2));
    expect(seen).not.toContain("loading");
    expect(result.current.status).toBe("ready");
  });

  it("ignores an anomaly for another agent when the feed is filtered to one", async () => {
    await readyFeed({ agentId: AGENT, limit: 10 });
    burst(["anomaly.detected", anomaly("a1", "someone-else"), "1"]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetchAnomaliesMock).toHaveBeenCalledTimes(1);
  });

  it("keeps live warnings the refetched page does not include", async () => {
    const { result } = await readyFeed();
    burst(["budget.warning", warning(), "1"]);
    const liveId = events(result.current)[0]?.id;

    burst(["anomaly.detected", anomaly("a1"), "2"]);
    await waitFor(() => expect(fetchAnomaliesMock).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(events(result.current)[0]?.id).toBe(liveId));
  });
});

describe("useAnomalies reset", () => {
  it("refetches the page and drops the rows the stream added", async () => {
    const { result } = await readyFeed();
    const snapshotIds = events(result.current).map((row) => row.id);
    burst(["budget.warning", warning(), "1"]);
    expect(events(result.current)).toHaveLength(snapshotIds.length + 1);

    burst(["reset", { reason: "buffer-expired" }, "1"]);

    await waitFor(() => expect(fetchAnomaliesMock).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(events(result.current).map((row) => row.id)).toEqual(snapshotIds));
  });
});

describe("useAnomalies paging", () => {
  it("ignores the stream on a later page, so the rows being read never move", async () => {
    const first = await realFetchAnomalies({ limit: 5 });
    const { result } = await readyFeed({ cursor: first.nextCursor, limit: 5 });
    const ids = events(result.current).map((row) => row.id);

    burst(["budget.warning", warning(), "1"], ["anomaly.detected", anomaly("a1"), "2"]);
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(events(result.current).map((row) => row.id)).toEqual(ids);
    expect(fetchAnomaliesMock).toHaveBeenCalledTimes(1);
  });
});

describe("useAnomalies burst coalescing", () => {
  it("applies a burst in one batch and refetches once", async () => {
    let renders = 0;
    const hook = renderHook(() => {
      renders += 1;
      return useAnomalies({ limit: 10 });
    });
    await waitFor(() => expect(hook.result.current.status).toBe("ready"));
    const before = events(hook.result.current).length;
    const rendersBefore = renders;

    act(() => {
      const es = FakeEventSource.latest();
      for (let i = 0; i < 5; i++) es.emit("anomaly.detected", anomaly(`burst-${i}`), String(i + 1));
      for (let i = 0; i < 3; i++) {
        es.emit("budget.warning", warning({ at: `2026-12-01T0${i}:00:00.000Z` }), String(i + 6));
      }
      // Nothing is applied until the frame runs.
      expect(events(hook.result.current)).toHaveLength(before);
      flushFrames();
    });

    expect(events(hook.result.current)).toHaveLength(before + 3);
    // One render for the batch: React batches every update the frame makes.
    expect(renders - rendersBefore).toBe(1);
    await waitFor(() => expect(fetchAnomaliesMock).toHaveBeenCalledTimes(2));
  });
});

describe("useAnomalies schema validation", () => {
  it("drops events that fail their schema and never refetches for them", async () => {
    const { result } = await readyFeed();
    const before = events(result.current).length;
    const { usedAmount: _missing, ...noUsed } = warning();

    burst(
      ["budget.warning", noUsed, "1"],
      ["budget.warning", warning({ usedAmount: "4.5" }), "2"],
      ["anomaly.detected", { id: "a1" }, "3"],
    );
    act(() => {
      // Not JSON at all.
      FakeEventSource.latest().dispatch(
        "anomaly.detected",
        new MessageEvent("anomaly.detected", { data: "{not json", lastEventId: "4" }),
      );
      flushFrames();
    });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(events(result.current)).toHaveLength(before);
    expect(fetchAnomaliesMock).toHaveBeenCalledTimes(1);
  });
});

describe("useAnomalies stream status", () => {
  it("reports the stream status on the ready state", async () => {
    const { result } = await readyFeed();
    await waitFor(() => {
      if (result.current.status !== "ready") throw new Error("not ready");
      expect(result.current.stream).toBe("live");
    });
    act(() => FakeEventSource.latest().emitError());
    if (result.current.status !== "ready") throw new Error("not ready");
    expect(result.current.stream).toBe("reconnecting");
  });
});
