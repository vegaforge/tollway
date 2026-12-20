import { signedReceiptSchema } from "@vegaforge/tollway-core";
import { streamSSE } from "hono/streaming";
import { z } from "zod";
import type { ServiceModule } from "./app.js";
import { tenantOf } from "./auth.js";
import { errorBodySchema } from "./errors.js";
import { describeError, type ServiceLogger } from "./logger.js";
import { defineRoute } from "./routes.js";
import { type TenantScope, tenantPartitionKey } from "./tenancy.js";

/**
 * Tenant-scoped live event stream (#358): `GET /v1/events/stream` serves
 * typed server-sent events to the dashboard, authenticated and scoped like
 * every other `/v1` route (#345). Each tenant has its own bounded buffer and
 * its own id sequence, so a stream can only ever replay or deliver events its
 * key's `(orgId, projectId)` published, and a `Last-Event-ID` from one tenant
 * means nothing in another.
 *
 * The buffer is in process memory. With several replicas, ids are only
 * monotonic within one replica, so a client that reconnects to another
 * replica gets a `reset`. See docs/dashboard-data-contracts.md, "Stream
 * ordering and resume".
 */

/** Event types a stream can carry, apart from the `reset` control event. */
export const liveEventTypes = [
  "receipt.created",
  "channel.opened",
  "channel.closed",
  "budget.warning",
  "anomaly.detected",
  "metrics.delta",
] as const;

/** A data event a stream can carry. */
export type LiveEventType = (typeof liveEventTypes)[number];

const amountSchema = z.string().regex(/^\d+$/);

/**
 * The payload schema for each event type. A payload is checked against its
 * schema when it is published, so a stream never carries one the dashboard
 * would reject. Keep in sync with apps/dashboard/src/lib/event-schemas.ts and
 * docs/dashboard-data-contracts.md, "Stream event types".
 */
export const liveEventDataSchemas = {
  "receipt.created": signedReceiptSchema,
  "channel.opened": z.object({
    channelId: z.string().min(1),
    counterparty: z.string().min(1),
    deposit: amountSchema,
    asset: z.string().min(1),
    openedAt: z.iso.datetime(),
  }),
  "channel.closed": z.object({
    channelId: z.string().min(1),
    counterparty: z.string().min(1),
    settled: amountSchema,
    asset: z.string().min(1),
    closedAt: z.iso.datetime(),
  }),
  "budget.warning": z.object({
    agentId: z.string().min(1),
    rule: z.string().min(1),
    usedAmount: amountSchema,
    limitAmount: amountSchema,
    asset: z.string().min(1),
    at: z.iso.datetime(),
    thresholdBps: z.number().int().min(1).max(10000).optional(),
    remainingAmount: amountSchema.optional(),
    resource: z.string().min(1).optional(),
    periodId: z.string().min(1).optional(),
    payee: z.string().min(1).optional(),
  }),
  "anomaly.detected": z.object({
    id: z.string().min(1),
    type: z.string().min(1),
    agentId: z.string().min(1),
    detail: z.string(),
    at: z.iso.datetime(),
  }),
  "metrics.delta": z.object({
    settledCount: z.number().int().nonnegative(),
    openChannels: z.number().int().nonnegative(),
    anomalyCount: z.number().int().nonnegative(),
    spendByAsset: z.record(z.string(), amountSchema),
    at: z.iso.datetime(),
  }),
} as const satisfies Record<LiveEventType, z.ZodType>;

/** Why a stream sent `reset`: the client must refetch its snapshots. */
export type LiveResetReason = "buffer-expired" | "filter-changed";

/** True when `value` names a data event a stream can carry. */
export function isLiveEventType(value: string): value is LiveEventType {
  return (liveEventTypes as readonly string[]).includes(value);
}

/** One buffered event. `data` is the serialized payload, sent as the SSE `data:` line. */
export type LiveEvent = {
  /**
   * Increases by one per published event, per tenant, starting at 1. Streams
   * send it as `<epoch>-<id>`; see {@link LiveEventHub.epoch}.
   */
  id: number;
  type: LiveEventType;
  data: string;
};

/** What {@link LiveEventHub.publish} did with an event. */
export type LivePublishOutcome =
  | { ok: true; id: number }
  | { ok: false; reason: "invalid-payload"; issues: readonly string[] };

/** Per-tenant event buffers that streams read from and modules publish into. */
export interface LiveEventHub {
  /**
   * Names this hub's id sequence. Stream ids carry it, so a `Last-Event-ID`
   * from another hub, such as the one before a restart, is never mistaken
   * for a position in this one.
   */
  readonly epoch: string;
  /**
   * Validates `data` against the schema for `type` and appends it to the
   * tenant's buffer. An invalid payload is refused and nothing is stored.
   */
  publish(tenant: TenantScope, type: LiveEventType, data: unknown): LivePublishOutcome;
  /**
   * Events after `afterId`, oldest first. Returns `null` when `afterId` cannot
   * be resumed from: older than the oldest retained event, or newer than the
   * latest one.
   */
  since(tenant: TenantScope, afterId: number): readonly LiveEvent[] | null;
  /** Every retained event, oldest first. */
  snapshot(tenant: TenantScope): readonly LiveEvent[];
  /** The id of the tenant's latest event, or 0 before its first. */
  latestId(tenant: TenantScope): number;
  /** Calls `listener` after each event the tenant publishes. Returns the unsubscribe function. */
  subscribe(tenant: TenantScope, listener: () => void): () => void;
}

/** Default number of events retained per tenant. */
export const DEFAULT_LIVE_BUFFER_CAPACITY = 1_000;

/** Options passed to {@link createLiveEventHub}. */
export type LiveEventHubOptions = {
  /** Events retained per tenant. Defaults to {@link DEFAULT_LIVE_BUFFER_CAPACITY}. */
  capacity?: number;
  /**
   * The hub's {@link LiveEventHub.epoch}: 1 to 32 lowercase letters or digits.
   * Defaults to a random value, so every process gets its own.
   */
  epoch?: string;
};

const EPOCH_SHAPE = /^[a-z0-9]{1,32}$/;

function randomEpoch(): string {
  const bytes = new Uint8Array(6);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

type TenantBuffer = {
  events: LiveEvent[];
  nextId: number;
  listeners: Set<() => void>;
};

/** Creates an in-memory {@link LiveEventHub}. */
export function createLiveEventHub(options: LiveEventHubOptions = {}): LiveEventHub {
  const capacity = options.capacity ?? DEFAULT_LIVE_BUFFER_CAPACITY;
  if (!Number.isInteger(capacity) || capacity < 1) {
    throw new RangeError(`capacity must be a positive integer, got ${capacity}`);
  }
  const epoch = options.epoch ?? randomEpoch();
  if (!EPOCH_SHAPE.test(epoch)) {
    throw new RangeError(`epoch must be 1 to 32 lowercase letters or digits, got ${epoch}`);
  }
  const buffers = new Map<string, TenantBuffer>();

  // Reads never create a buffer, so a tenant that only listens leaves no
  // entry behind once its last stream closes.
  const peek = (tenant: TenantScope): TenantBuffer | undefined =>
    buffers.get(tenantPartitionKey(tenant));
  const bufferFor = (tenant: TenantScope): TenantBuffer => {
    const key = tenantPartitionKey(tenant);
    let buffer = buffers.get(key);
    if (buffer === undefined) {
      buffer = { events: [], nextId: 1, listeners: new Set() };
      buffers.set(key, buffer);
    }
    return buffer;
  };

  return {
    epoch,
    publish(tenant, type, data) {
      const parsed = liveEventDataSchemas[type].safeParse(data);
      if (!parsed.success) {
        return {
          ok: false,
          reason: "invalid-payload",
          issues: parsed.error.issues.map(
            (issue) => `${issue.path.map(String).join(".") || "(root)"}: ${issue.message}`,
          ),
        };
      }
      const buffer = bufferFor(tenant);
      const id = buffer.nextId;
      buffer.nextId += 1;
      buffer.events.push({ id, type, data: JSON.stringify(parsed.data) });
      if (buffer.events.length > capacity) buffer.events.shift();
      for (const listener of buffer.listeners) listener();
      return { ok: true, id };
    },
    since(tenant, afterId) {
      const buffer = peek(tenant);
      const latest = buffer === undefined ? 0 : buffer.nextId - 1;
      if (afterId > latest) return null;
      const oldest = buffer?.events[0];
      if (buffer === undefined || oldest === undefined) return [];
      if (afterId < oldest.id - 1) return null;
      return buffer.events.filter((event) => event.id > afterId);
    },
    snapshot(tenant) {
      return [...(peek(tenant)?.events ?? [])];
    },
    latestId(tenant) {
      const buffer = peek(tenant);
      return buffer === undefined ? 0 : buffer.nextId - 1;
    },
    subscribe(tenant, listener) {
      const key = tenantPartitionKey(tenant);
      const buffer = bufferFor(tenant);
      buffer.listeners.add(listener);
      return () => {
        buffer.listeners.delete(listener);
        // A buffer with no events has handed out no ids, so dropping it
        // loses nothing.
        if (
          buffer.listeners.size === 0 &&
          buffer.events.length === 0 &&
          buffers.get(key) === buffer
        ) {
          buffers.delete(key);
        }
      };
    },
  };
}

/**
 * Publishes an event a module produced and logs, without the payload, any
 * event the stream schema refuses. The caller's own write has already
 * succeeded, so a refused live event never fails the request.
 */
export function publishLiveEvent(
  hub: LiveEventHub,
  logger: ServiceLogger,
  tenant: TenantScope,
  type: LiveEventType,
  data: unknown,
): LivePublishOutcome {
  const outcome = hub.publish(tenant, type, data);
  if (!outcome.ok) {
    logger.warn("live-event-refused", {
      orgId: tenant.orgId,
      projectId: tenant.projectId,
      type,
      issues: outcome.issues.length,
    });
  }
  return outcome;
}

/** Default interval between heartbeat comments on an idle stream. */
export const DEFAULT_HEARTBEAT_MS = 15_000;

/** Options passed to {@link liveEventsModule}. */
export type LiveEventsModuleOptions = {
  /**
   * Whether a connection without `Last-Event-ID` receives the tenant's
   * buffered events after its opening `reset`. Defaults to `true`, so a new
   * dashboard tab starts with the recent events instead of an empty feed.
   * Set `false` when clients load their snapshot over REST and only want
   * events from now on.
   */
  replayOnConnect?: boolean;
  /** Milliseconds between heartbeat comments while no event arrives. */
  heartbeatMs?: number;
};

/** Query schema for `GET /v1/events/stream`. */
export const liveEventsQuerySchema = z.strictObject({
  types: z.string().optional(),
});

/** The requested event types, or `null` for every type. Unknown names are ignored. */
function parseTypeFilter(param: string | undefined): ReadonlySet<LiveEventType> | null {
  if (param === undefined) return null;
  const requested = new Set<LiveEventType>();
  for (const name of param.split(",")) {
    const trimmed = name.trim();
    if (isLiveEventType(trimmed)) requested.add(trimmed);
  }
  return requested.size > 0 ? requested : null;
}

/**
 * What the client's `Last-Event-ID` says: nothing usable (start fresh), an id
 * from another hub's sequence (it must refetch), or a position in this one.
 */
type ResumePoint =
  | { kind: "fresh" }
  | { kind: "other-epoch" }
  | { kind: "position"; afterId: number };

const WIRE_ID = /^([a-z0-9]{1,32})-(\d{1,15})$/;

/** The id written on the wire: the hub's epoch, a dash, then the sequence number. */
function wireId(epoch: string, id: number): string {
  return `${epoch}-${id}`;
}

function parseLastEventId(header: string | undefined, epoch: string): ResumePoint {
  const match = header === undefined ? null : WIRE_ID.exec(header.trim());
  if (match === null) return { kind: "fresh" };
  if (match[1] !== epoch) return { kind: "other-epoch" };
  return { kind: "position", afterId: Number(match[2]) };
}

/** Builds the tenant-scoped live event stream module (`GET /v1/events/stream`). */
export function liveEventsModule(options: LiveEventsModuleOptions = {}): ServiceModule {
  const replayOnConnect = options.replayOnConnect ?? true;
  const heartbeatMs = options.heartbeatMs ?? DEFAULT_HEARTBEAT_MS;
  if (!Number.isInteger(heartbeatMs) || heartbeatMs < 1) {
    throw new RangeError(`heartbeatMs must be a positive integer, got ${heartbeatMs}`);
  }

  return ({ liveEvents, logger }) => [
    defineRoute({
      method: "get",
      path: "/v1/events/stream",
      summary: "Live event stream",
      description:
        "Server-sent events for the calling key's org and project only. Send Last-Event-ID to resume; a `reset` event means the client must refetch its snapshots. Filter with ?types=receipt.created,anomaly.detected.",
      tags: ["events"],
      scope: "read",
      request: { query: liveEventsQuerySchema },
      responses: {
        200: { description: "A text/event-stream that stays open until the client disconnects." },
        400: { description: "The query did not match the schema.", schema: errorBodySchema },
        401: { description: "No valid API key.", schema: errorBodySchema },
        403: { description: "The key lacks the read scope.", schema: errorBodySchema },
      },
      handler: (c, { query }) => {
        const tenant = tenantOf(c);
        const filter = parseTypeFilter(query.types);
        const resume = parseLastEventId(c.req.header("Last-Event-ID"), liveEvents.epoch);

        return streamSSE(
          c,
          async (stream) => {
            // Wakes the idle wait when the tenant publishes or the client leaves.
            // `pending` covers a publish that lands while the stream is busy
            // writing, before it starts to wait.
            let wake: (() => void) | undefined;
            let pending = false;
            const unsubscribe = liveEvents.subscribe(tenant, () => {
              pending = true;
              wake?.();
            });
            stream.onAbort(() => wake?.());

            const send = async (event: LiveEvent): Promise<void> => {
              if (filter !== null && !filter.has(event.type)) return;
              await stream.writeSSE({
                event: event.type,
                data: event.data,
                id: wireId(liveEvents.epoch, event.id),
              });
            };
            const sendReset = async (reason: LiveResetReason, id: number): Promise<void> => {
              await stream.writeSSE({
                event: "reset",
                data: JSON.stringify({ reason }),
                id: wireId(liveEvents.epoch, id),
              });
            };
            const idle = (): Promise<void> =>
              new Promise((resolve) => {
                const done = () => {
                  clearTimeout(timer);
                  wake = undefined;
                  resolve();
                };
                const timer = setTimeout(done, heartbeatMs);
                wake = done;
              });

            try {
              // The id of the newest event this stream has passed, delivered or
              // filtered out. Every read below asks for events after it.
              let cursor: number;
              const missed =
                resume.kind === "position" ? liveEvents.since(tenant, resume.afterId) : null;
              if (resume.kind === "position" && missed !== null) {
                cursor = resume.afterId;
                for (const event of missed) {
                  if (stream.aborted) return;
                  await send(event);
                  cursor = event.id;
                }
              } else {
                // Read the latest id and the backlog together, before any
                // await, so an event published meanwhile is read once, below.
                cursor = liveEvents.latestId(tenant);
                const fresh = resume.kind === "fresh";
                const backlog = replayOnConnect && fresh ? liveEvents.snapshot(tenant) : [];
                await sendReset(fresh ? "filter-changed" : "buffer-expired", cursor);
                for (const event of backlog) {
                  if (stream.aborted) return;
                  await send(event);
                }
              }

              while (!stream.aborted) {
                pending = false;
                const next = liveEvents.since(tenant, cursor);
                if (next === null) {
                  // This client fell further behind than the buffer holds.
                  cursor = liveEvents.latestId(tenant);
                  await sendReset("buffer-expired", cursor);
                  continue;
                }
                if (next.length > 0) {
                  for (const event of next) {
                    if (stream.aborted) return;
                    await send(event);
                    cursor = event.id;
                  }
                  continue;
                }
                await stream.write(": heartbeat\n\n");
                if (!pending) await idle();
              }
            } finally {
              unsubscribe();
              wake?.();
            }
          },
          async (error) => {
            logger.warn("live-stream-failed", {
              orgId: tenant.orgId,
              projectId: tenant.projectId,
              ...describeError(error),
            });
          },
        );
      },
    }),
  ];
}
