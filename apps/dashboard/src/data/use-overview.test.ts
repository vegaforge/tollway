/** #358: the Overview refetches its snapshot when the stream reports a change. */

import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeEventSource } from "@/test/fake-event-source";

vi.hoisted(() => {
  process.env.NEXT_PUBLIC_LIVE_UPDATES = "true";
});

const fetchOverviewMock = vi.hoisted(() => vi.fn());
vi.mock("./overview", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./overview")>();
  return { ...actual, fetchOverview: fetchOverviewMock };
});

const { fetchOverview: realFetchOverview } =
  await vi.importActual<typeof import("./overview")>("./overview");
const { useOverview } = await import("./use-overview");

const AT = "2026-12-01T00:00:00.000Z";
const CHANNEL_OPENED = {
  channelId: "ch-new",
  counterparty: "GNEW",
  deposit: "5000000000",
  asset: "USDC",
  openedAt: AT,
};
const CHANNEL_CLOSED = {
  channelId: "ch-new",
  counterparty: "GNEW",
  settled: "100",
  asset: "USDC",
  closedAt: AT,
};

let frames: FrameRequestCallback[] = [];

beforeEach(() => {
  FakeEventSource.reset();
  frames = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
    frames.push(cb);
    return frames.length;
  });
  fetchOverviewMock.mockReset();
  fetchOverviewMock.mockImplementation(realFetchOverview);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function burst(...events: Array<[string, unknown]>) {
  act(() => {
    for (const [index, [type, data]] of events.entries()) {
      FakeEventSource.latest().emit(type, data, String(index + 1));
    }
    const pending = frames;
    frames = [];
    for (const frame of pending) frame(0);
  });
}

async function readyOverview() {
  const hook = renderHook(() => useOverview());
  await waitFor(() => expect(hook.result.current.status).toBe("ready"));
  return hook;
}

describe("useOverview live refetch", () => {
  it("subscribes to the receipt and channel events only", async () => {
    await readyOverview();
    const url = decodeURIComponent(FakeEventSource.latest().url);
    expect(url).toContain("channel.closed,channel.opened,receipt.created");
  });

  it.each([
    ["channel.opened", CHANNEL_OPENED],
    ["channel.closed", CHANNEL_CLOSED],
  ])("refetches the snapshot on %s, keeping the figures on screen", async (type, data) => {
    const { result } = await readyOverview();
    burst([type, data]);
    expect(result.current.status).toBe("ready");
    await waitFor(() => expect(fetchOverviewMock).toHaveBeenCalledTimes(2));
    expect(result.current.status).toBe("ready");
  });

  it("refetches once for a burst of events in one frame", async () => {
    await readyOverview();
    burst(
      ["channel.opened", CHANNEL_OPENED],
      ["channel.closed", CHANNEL_CLOSED],
      ["channel.opened", { ...CHANNEL_OPENED, channelId: "ch-2" }],
    );
    await waitFor(() => expect(fetchOverviewMock).toHaveBeenCalledTimes(2));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetchOverviewMock).toHaveBeenCalledTimes(2);
  });

  it("refetches on reset", async () => {
    await readyOverview();
    burst(["reset", { reason: "buffer-expired" }]);
    await waitFor(() => expect(fetchOverviewMock).toHaveBeenCalledTimes(2));
  });

  it("does not refetch for an event that fails its schema", async () => {
    await readyOverview();
    burst(["channel.opened", { channelId: "ch-new" }]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetchOverviewMock).toHaveBeenCalledTimes(1);
  });

  it("keeps the last snapshot and reports the stream status", async () => {
    const { result } = await readyOverview();
    await waitFor(() => {
      if (result.current.status !== "ready") throw new Error("not ready");
      expect(result.current.stream).toBe("live");
    });
  });
});
