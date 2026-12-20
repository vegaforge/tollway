/**
 * #358: the live event stream as a tenant-scoped route of the service.
 * Ported from apps/tollway-service (#304), plus tenant isolation, replay on
 * connect, and the resume and heartbeat edge cases.
 */

import {
  buildReceipt,
  Ed25519Signer,
  Ed25519Verifier,
  type SignedReceipt,
  signReceipt,
} from "@vegaforge/tollway-core";
import { beforeAll, describe, expect, it } from "vitest";
import { createService } from "./app.js";
import { hashApiKey } from "./auth.js";
import { parseServiceConfig } from "./config.js";
import { ingestModule } from "./ingest.js";
import {
  createLiveEventHub,
  type LiveEventHub,
  type LiveEventsModuleOptions,
  liveEventsModule,
} from "./live-events.js";
import { receiptsModule } from "./receipts.js";
import type { TenantScope } from "./tenancy.js";
import { bearer, captureLogger } from "./test-support.js";

const TENANT_A: TenantScope = { orgId: "org-alpha", projectId: "proj-one" };
const TENANT_B: TenantScope = { orgId: "org-bravo", projectId: "proj-one" };

const KEYS = {
  readerA: "live-reader-alpha-0123456789abcdef",
  ingesterA: "live-ingester-alpha-0123456789abcdef",
  readerB: "live-reader-bravo-0123456789abcdef",
  ingesterB: "live-ingester-bravo-0123456789abcdef",
} as const;

const PAYER = "GAGENTXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const PAYEE = "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const ASSET = "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
const AT = "2026-12-01T12:00:00.000Z";

/** The epoch of every hub {@link service} builds unless a test passes its own. */
const EPOCH = "test";
/** An id as the stream writes it. */
const wire = (id: number, epoch = EPOCH) => `${epoch}-${id}`;

async function config() {
  const key = async (name: string, tenant: TenantScope, secret: string, scopes: string[]) => ({
    name,
    ...tenant,
    sha256: await hashApiKey(secret),
    scopes,
  });
  return parseServiceConfig({
    env: {
      TOLLWAY_SERVICE_PORT: "8787",
      TOLLWAY_SERVICE_API_KEYS: JSON.stringify([
        await key("reader-a", TENANT_A, KEYS.readerA, ["read"]),
        await key("ingester-a", TENANT_A, KEYS.ingesterA, ["ingest"]),
        await key("reader-b", TENANT_B, KEYS.readerB, ["read"]),
        await key("ingester-b", TENANT_B, KEYS.ingesterB, ["ingest"]),
      ]),
    },
  });
}

async function service(
  options: { hub?: LiveEventHub; live?: LiveEventsModuleOptions; withIngest?: boolean } = {},
) {
  const hub = options.hub ?? createLiveEventHub({ epoch: EPOCH });
  const logger = captureLogger();
  const verifier = await Ed25519Verifier.forSigner(signer);
  const app = createService({
    config: await config(),
    logger,
    liveEvents: hub,
    modules: [
      liveEventsModule(options.live),
      ...(options.withIngest ? [ingestModule({ verifier }), receiptsModule({ verifier })] : []),
    ],
  });
  return { app, hub, logger };
}

let signer: Ed25519Signer;
beforeAll(async () => {
  signer = await Ed25519Signer.generate("live-events-test");
});

async function makeReceipt(id: string): Promise<SignedReceipt> {
  return signReceipt(
    buildReceipt({
      payer: PAYER,
      payee: PAYEE,
      amount: "10000",
      asset: ASSET,
      resource: `https://api.example.com/item-${id}`,
      model: "x402",
      settlement: { kind: "transaction", txHash: `tx${id}` },
      network: "testnet",
    }),
    signer,
  );
}

function anomaly(id: string, agentId = "agent-1") {
  return { id, type: "spend-spike", agentId, detail: "spend above threshold", at: AT };
}

function metrics(settledCount: number) {
  return { settledCount, openChannels: 0, anomalyCount: 0, spendByAsset: {}, at: AT };
}

function channelOpened(channelId: string) {
  return { channelId, counterparty: PAYEE, deposit: "1000000", asset: ASSET, openedAt: AT };
}

type SseMessage = { event: string; data: string; id: string | null };

/** Parses SSE text into messages. Comment lines are dropped. */
function parseSse(text: string): SseMessage[] {
  const messages: SseMessage[] = [];
  let current: SseMessage | null = null;
  for (const line of text.split("\n")) {
    if (line.startsWith(":")) continue;
    if (line === "") {
      if (current !== null) messages.push(current);
      current = null;
      continue;
    }
    const colon = line.indexOf(":");
    const field = colon === -1 ? line : line.slice(0, colon);
    const value = colon === -1 ? "" : line.slice(colon + 2);
    current ??= { event: "", data: "", id: null };
    if (field === "event") current.event = value;
    else if (field === "data") current.data += value;
    else if (field === "id") current.id = value;
  }
  if (current !== null) messages.push(current);
  return messages;
}

/** An open stream the test reads from step by step. */
function openReader(response: Response) {
  const reader = response.body?.getReader();
  if (reader === undefined) throw new Error("the response has no body");
  const decoder = new TextDecoder();
  let text = "";
  return {
    /** Reads until `heartbeats` heartbeat comments have arrived in total. */
    async untilHeartbeat(heartbeats = 1): Promise<SseMessage[]> {
      while (text.split(": heartbeat").length - 1 < heartbeats) {
        const { done, value } = await reader.read();
        if (done) break;
        text += decoder.decode(value, { stream: true });
      }
      return parseSse(text);
    },
    async close(): Promise<void> {
      await reader.cancel();
    },
  };
}

/** Everything a stream sends before its first heartbeat, then disconnects. */
async function firstBatch(response: Response): Promise<SseMessage[]> {
  const stream = openReader(response);
  const messages = await stream.untilHeartbeat();
  await stream.close();
  return messages;
}

function streamRequest(
  key: string,
  options: { query?: string; lastEventId?: string } = {},
): [string, RequestInit] {
  const headers: Record<string, string> = bearer(key);
  if (options.lastEventId !== undefined) headers["Last-Event-ID"] = options.lastEventId;
  return [`/v1/events/stream${options.query ?? ""}`, { headers }];
}

const data = (messages: SseMessage[]) => messages.filter((m) => m.event !== "reset");

describe("GET /v1/events/stream authentication (#345 rules)", () => {
  it("returns 401 without a key and with an unknown key", async () => {
    const { app } = await service();
    expect((await app.request("/v1/events/stream")).status).toBe(401);
    const unknown = await app.request(...streamRequest("not-a-configured-key-0123456789"));
    expect(unknown.status).toBe(401);
  });

  it("returns 403 for a tenant key without the read scope", async () => {
    const { app } = await service();
    const response = await app.request(...streamRequest(KEYS.ingesterA));
    expect(response.status).toBe(403);
  });

  it("opens a text/event-stream for a key with the read scope", async () => {
    const { app } = await service();
    const response = await app.request(...streamRequest(KEYS.readerA));
    expect(response.status).toBe(200);
    expect(response.headers.get("content-type")).toMatch(/text\/event-stream/);
    await response.body?.cancel();
  });

  it("rejects an unknown query parameter", async () => {
    const { app } = await service();
    const response = await app.request(...streamRequest(KEYS.readerA, { query: "?tenant=x" }));
    expect(response.status).toBe(400);
  });
});

describe("GET /v1/events/stream ordering and filtering", () => {
  it("delivers buffered events in ascending id order after the opening reset", async () => {
    const { app, hub } = await service();
    hub.publish(TENANT_A, "anomaly.detected", anomaly("a1"));
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    hub.publish(TENANT_A, "channel.opened", channelOpened("CH1"));

    const messages = await firstBatch(await app.request(...streamRequest(KEYS.readerA)));
    expect(messages[0]).toMatchObject({ event: "reset", id: wire(3) });
    expect(JSON.parse(messages[0]?.data ?? "{}")).toEqual({ reason: "filter-changed" });
    expect(data(messages).map((m) => m.id)).toEqual([wire(1), wire(2), wire(3)]);
  });

  it("filters to the requested types and ignores unknown names", async () => {
    const { app, hub } = await service();
    hub.publish(TENANT_A, "anomaly.detected", anomaly("a1"));
    hub.publish(TENANT_A, "channel.opened", channelOpened("CH1"));
    hub.publish(TENANT_A, "metrics.delta", metrics(1));

    const messages = await firstBatch(
      await app.request(
        ...streamRequest(KEYS.readerA, { query: "?types=anomaly.detected,metrics.delta,nope" }),
      ),
    );
    expect(data(messages).map((m) => m.event)).toEqual(["anomaly.detected", "metrics.delta"]);
  });

  it("keeps sending heartbeats after skipping a filtered-out event", async () => {
    // The #304 route only moved its cursor past events it delivered, so one
    // filtered-out event made it rescan forever and never send a heartbeat.
    const { app, hub } = await service({ live: { heartbeatMs: 5 } });
    const stream = openReader(
      await app.request(...streamRequest(KEYS.readerA, { query: "?types=metrics.delta" })),
    );
    await stream.untilHeartbeat(1);
    hub.publish(TENANT_A, "anomaly.detected", anomaly("a1"));
    hub.publish(TENANT_A, "metrics.delta", metrics(7));
    const messages = await stream.untilHeartbeat(3);
    await stream.close();
    expect(data(messages).map((m) => m.event)).toEqual(["metrics.delta"]);
  });
});

describe("GET /v1/events/stream live delivery", () => {
  it("delivers an event published while connected without waiting for a heartbeat", async () => {
    // One heartbeat per minute: the event can only arrive this fast if
    // publishing wakes the stream.
    const { app, hub } = await service({ live: { heartbeatMs: 60_000 } });
    const stream = openReader(await app.request(...streamRequest(KEYS.readerA)));
    await stream.untilHeartbeat(1);
    hub.publish(TENANT_A, "anomaly.detected", anomaly("live-1"));
    const messages = await stream.untilHeartbeat(2);
    await stream.close();
    expect(data(messages)).toEqual([
      expect.objectContaining({ event: "anomaly.detected", id: wire(1) }),
    ]);
  });

  it("sends a reset when a connected client falls behind the buffer", async () => {
    const hub = createLiveEventHub({ capacity: 2, epoch: EPOCH });
    const { app } = await service({ hub, live: { heartbeatMs: 60_000 } });
    const stream = openReader(
      await app.request(...streamRequest(KEYS.readerA, { query: "?types=metrics.delta" })),
    );
    await stream.untilHeartbeat(1);
    // Published synchronously, so the stream reads after all three: event 1
    // is gone from a two-event buffer before it can be sent.
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    hub.publish(TENANT_A, "metrics.delta", metrics(2));
    hub.publish(TENANT_A, "metrics.delta", metrics(3));
    const messages = await stream.untilHeartbeat(2);
    await stream.close();
    expect(messages.map((m) => m.event)).toEqual(["reset", "reset"]);
    expect(JSON.parse(messages[1]?.data ?? "{}")).toEqual({ reason: "buffer-expired" });
    expect(messages[1]?.id).toBe(wire(3));
  });
});

describe("GET /v1/events/stream resume", () => {
  it("replays only events after Last-Event-ID, with no reset", async () => {
    const { app, hub } = await service();
    for (let i = 1; i <= 3; i++) hub.publish(TENANT_A, "metrics.delta", metrics(i));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(1) })),
    );
    expect(messages.map((m) => m.id)).toEqual([wire(2), wire(3)]);
  });

  it("sends nothing when Last-Event-ID is the latest id", async () => {
    const { app, hub } = await service();
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(1) })),
    );
    expect(messages).toEqual([]);
  });

  it("resets when Last-Event-ID is older than the buffer", async () => {
    const hub = createLiveEventHub({ capacity: 3, epoch: EPOCH });
    const { app } = await service({ hub });
    for (let i = 1; i <= 5; i++) hub.publish(TENANT_A, "metrics.delta", metrics(i));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(1) })),
    );
    expect(messages).toHaveLength(1);
    expect(messages[0]).toMatchObject({ event: "reset", id: wire(5) });
    expect(JSON.parse(messages[0]?.data ?? "{}")).toEqual({ reason: "buffer-expired" });
  });

  it("resets when Last-Event-ID is newer than any event, as after a restart", async () => {
    // Without the reset the client would wait for id 42 and miss ids 1 to 41.
    const { app, hub } = await service();
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(42) })),
    );
    expect(messages).toEqual([
      expect.objectContaining({ event: "reset", id: wire(1), data: '{"reason":"buffer-expired"}' }),
    ]);
  });

  it("resets instead of resuming with a Last-Event-ID from before a restart", async () => {
    // The old process numbered events 1 to 3. The new one has already
    // published 5, so a bare count would resume after 3 and skip 1 to 3.
    const before = await service({ hub: createLiveEventHub({ epoch: "boot1" }) });
    for (let i = 1; i <= 3; i++) before.hub.publish(TENANT_A, "metrics.delta", metrics(i));
    const seen = await firstBatch(await before.app.request(...streamRequest(KEYS.readerA)));
    const heldId = seen.at(-1)?.id ?? "";
    expect(heldId).toBe(wire(3, "boot1"));

    const after = await service({ hub: createLiveEventHub({ epoch: "boot2" }) });
    for (let i = 1; i <= 5; i++) after.hub.publish(TENANT_A, "metrics.delta", metrics(10 + i));
    const messages = await firstBatch(
      await after.app.request(...streamRequest(KEYS.readerA, { lastEventId: heldId })),
    );
    expect(messages).toEqual([
      expect.objectContaining({
        event: "reset",
        id: wire(5, "boot2"),
        data: '{"reason":"buffer-expired"}',
      }),
    ]);
  });

  it("gives every hub its own random epoch by default", () => {
    const first = createLiveEventHub().epoch;
    expect(first).toMatch(/^[a-z0-9]{1,32}$/);
    expect(createLiveEventHub().epoch).not.toBe(first);
  });

  it("rejects an epoch the wire id cannot carry", () => {
    expect(() => createLiveEventHub({ epoch: "Has-Dash" })).toThrow(RangeError);
    expect(() => createLiveEventHub({ epoch: "" })).toThrow(RangeError);
  });

  it("treats a malformed Last-Event-ID as a fresh connection", async () => {
    const { app, hub } = await service();
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: "1abc" })),
    );
    expect(messages.map((m) => m.event)).toEqual(["reset", "metrics.delta"]);
  });
});

describe("GET /v1/events/stream replay on connect", () => {
  it("replays the buffer after the opening reset by default", async () => {
    const { app, hub } = await service();
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    const messages = await firstBatch(await app.request(...streamRequest(KEYS.readerA)));
    expect(messages.map((m) => m.event)).toEqual(["reset", "metrics.delta"]);
  });

  it("sends only the reset, and then new events, when replayOnConnect is false", async () => {
    const { app, hub } = await service({ live: { replayOnConnect: false, heartbeatMs: 60_000 } });
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    const stream = openReader(await app.request(...streamRequest(KEYS.readerA)));
    const first = await stream.untilHeartbeat(1);
    expect(first).toEqual([expect.objectContaining({ event: "reset", id: wire(1) })]);

    hub.publish(TENANT_A, "metrics.delta", metrics(2));
    const all = await stream.untilHeartbeat(2);
    await stream.close();
    expect(data(all).map((m) => m.id)).toEqual([wire(2)]);
  });

  it("still resumes from Last-Event-ID when replayOnConnect is false", async () => {
    const { app, hub } = await service({ live: { replayOnConnect: false } });
    hub.publish(TENANT_A, "metrics.delta", metrics(1));
    hub.publish(TENANT_A, "metrics.delta", metrics(2));
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(1) })),
    );
    expect(messages.map((m) => m.id)).toEqual([wire(2)]);
  });
});

describe("tenant isolation", () => {
  it("never delivers another tenant's buffered or live events", async () => {
    const { app, hub } = await service({ live: { heartbeatMs: 60_000 } });
    hub.publish(TENANT_B, "anomaly.detected", anomaly("b-buffered", "agent-b"));

    const streamA = openReader(await app.request(...streamRequest(KEYS.readerA)));
    const streamB = openReader(await app.request(...streamRequest(KEYS.readerB)));
    await streamA.untilHeartbeat(1);
    await streamB.untilHeartbeat(1);

    hub.publish(TENANT_B, "anomaly.detected", anomaly("b-live", "agent-b"));
    hub.publish(TENANT_A, "anomaly.detected", anomaly("a-live", "agent-a"));

    const seenA = await streamA.untilHeartbeat(2);
    const seenB = await streamB.untilHeartbeat(2);
    await streamA.close();
    await streamB.close();

    const ids = (messages: SseMessage[]) =>
      data(messages).map((m) => (JSON.parse(m.data) as { id: string }).id);
    expect(ids(seenA)).toEqual(["a-live"]);
    expect(ids(seenB)).toEqual(["b-buffered", "b-live"]);
  });

  it("numbers each tenant's events separately, so a Last-Event-ID cannot reach across", async () => {
    const { app, hub } = await service();
    for (let i = 1; i <= 5; i++) hub.publish(TENANT_B, "metrics.delta", metrics(i));
    hub.publish(TENANT_A, "metrics.delta", metrics(100));

    // Tenant B's latest id is 5. From tenant A that id is ahead of A's
    // latest (1), so A is reset and sees none of B's events.
    const messages = await firstBatch(
      await app.request(...streamRequest(KEYS.readerA, { lastEventId: wire(2) })),
    );
    expect(messages).toEqual([expect.objectContaining({ event: "reset", id: wire(1) })]);
    expect(hub.latestId(TENANT_A)).toBe(1);
    expect(hub.latestId(TENANT_B)).toBe(5);
  });

  it("only streams an ingested event to the ingesting key's tenant", async () => {
    const { app, hub } = await service({ withIngest: true, live: { heartbeatMs: 60_000 } });
    const streamA = openReader(await app.request(...streamRequest(KEYS.readerA)));
    const streamB = openReader(await app.request(...streamRequest(KEYS.readerB)));
    await streamA.untilHeartbeat(1);
    await streamB.untilHeartbeat(1);

    const ingested = await app.request("/v1/ingest", {
      method: "POST",
      headers: { ...bearer(KEYS.ingesterB), "Content-Type": "application/json" },
      body: JSON.stringify({
        events: [{ type: "anomaly.detected", at: AT, data: anomaly("b-ingested", "agent-b") }],
      }),
    });
    expect(ingested.status).toBe(202);
    const seenB = await streamB.untilHeartbeat(2);
    await streamB.close();
    expect(data(seenB).map((m) => m.event)).toEqual(["anomaly.detected"]);

    // A marker for tenant A: anything leaked from B would arrive before it.
    hub.publish(TENANT_A, "metrics.delta", metrics(9));
    const seenA = await streamA.untilHeartbeat(2);
    await streamA.close();
    expect(data(seenA).map((m) => m.event)).toEqual(["metrics.delta"]);
  });
});

describe("publishing", () => {
  it("refuses a payload that does not match the event schema and stores nothing", async () => {
    const hub = createLiveEventHub();
    const outcome = hub.publish(TENANT_A, "anomaly.detected", { id: "a1" });
    expect(outcome.ok).toBe(false);
    if (!outcome.ok) {
      expect(outcome.reason).toBe("invalid-payload");
      expect(outcome.issues.length).toBeGreaterThan(0);
    }
    expect(hub.latestId(TENANT_A)).toBe(0);
  });

  it("rejects a capacity below one", () => {
    expect(() => createLiveEventHub({ capacity: 0 })).toThrow(RangeError);
  });

  it("streams each newly stored receipt once, from POST /v1/receipts and /v1/ingest", async () => {
    const { app, hub } = await service({ withIngest: true });
    const first = await makeReceipt("r1");
    const second = await makeReceipt("r2");
    const ingestHeaders = { ...bearer(KEYS.ingesterA), "Content-Type": "application/json" };

    await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders,
      body: JSON.stringify({ receipts: [first] }),
    });
    // r1 again is a duplicate and must not be streamed twice.
    await app.request("/v1/ingest", {
      method: "POST",
      headers: ingestHeaders,
      body: JSON.stringify({ receipts: [first, second] }),
    });

    const events = hub.snapshot(TENANT_A);
    expect(events.map((e) => e.type)).toEqual(["receipt.created", "receipt.created"]);
    expect(events.map((e) => (JSON.parse(e.data) as SignedReceipt).receipt.id)).toEqual([
      first.receipt.id,
      second.receipt.id,
    ]);
    expect(hub.latestId(TENANT_B)).toBe(0);
  });

  it("never streams a receipt.created event sent in ingest events, which skips verification", async () => {
    const { app, hub } = await service({ withIngest: true });
    const genuine = await makeReceipt("r-forged");
    // A valid shape with a signature that does not match the body.
    const forged = { ...genuine, receipt: { ...genuine.receipt, amount: "99999999" } };
    const response = await app.request("/v1/ingest", {
      method: "POST",
      headers: { ...bearer(KEYS.ingesterA), "Content-Type": "application/json" },
      body: JSON.stringify({ events: [{ type: "receipt.created", at: AT, data: forged }] }),
    });
    expect(response.status).toBe(202);
    expect(hub.snapshot(TENANT_A)).toEqual([]);
  });

  it("logs, without the payload, an ingested event the stream schema refuses", async () => {
    const { app, hub, logger } = await service({ withIngest: true });
    const response = await app.request("/v1/ingest", {
      method: "POST",
      headers: { ...bearer(KEYS.ingesterA), "Content-Type": "application/json" },
      body: JSON.stringify({
        events: [{ type: "anomaly.detected", at: AT, data: { detail: "secret-ish detail" } }],
      }),
    });
    expect(response.status).toBe(202);
    expect(hub.latestId(TENANT_A)).toBe(0);
    const refused = logger.lines.find((line) => line.event === "live-event-refused");
    expect(refused?.fields).toMatchObject({
      orgId: TENANT_A.orgId,
      projectId: TENANT_A.projectId,
      type: "anomaly.detected",
    });
    expect(JSON.stringify(logger.lines)).not.toContain("secret-ish detail");
  });
});
