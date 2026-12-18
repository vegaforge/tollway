/**
 * Cross-process duplicate settlement detection (#366). After issue #335
 * removed the in-process check and #347 merged the shared settlement log
 * infrastructure, this module provides the `SettlementLog` interface and its
 * implementations so the gate can verify that no other process has already
 * settled a given payment identifier before it records a settlement.
 *
 * A duplicate is detected when two settlement entries share the same
 * `paymentKey` (the `<model>:<nonce>` key the gate derives from a signed
 * payment). When a duplicate is found, both settlement references are
 * reported through `onDuplicate` so an operator can investigate.
 */

/** One settlement recorded in the log. */
export type SettlementLogEntry = {
  /** The gate's `<model>:<nonce>` key, unique per real on-chain payment. */
  paymentKey: string;
  /**
   * An opaque reference that identifies where this settlement was recorded,
   * such as a process id, a request id or a cache key. Used only for
   * reporting duplicates; the log never acts on it.
   */
  ref: string;
  /** ISO 8601 timestamp at which the entry was written. */
  settledAt: string;
};

/** Both occurrences of a duplicated settlement, as reported to `onDuplicate`. */
export type DuplicateSettlementReport = {
  paymentKey: string;
  first: SettlementLogEntry;
  second: SettlementLogEntry;
};

/**
 * A durable log of settled payments, shared across all processes serving a
 * paywall. `record` checks for a prior entry and either returns `"ok"` or
 * returns `"duplicate"` with both entries so the caller can report and
 * suppress the second settlement.
 */
export interface SettlementLog {
  /**
   * Records a settlement. When an entry for `paymentKey` already exists,
   * resolves to `"duplicate"` with both references; when this is the first
   * entry, resolves to `"ok"`. Throws when the store fails.
   */
  record(
    entry: SettlementLogEntry,
  ): Promise<{ result: "ok" } | { result: "duplicate"; report: DuplicateSettlementReport }>;
}

/**
 * An in-process `SettlementLog`. Correct within one process; multiple
 * processes each running their own log share nothing. Use
 * `createRedisSettlementLog` when more than one process serves a paywall.
 */
export function createInMemorySettlementLog(): SettlementLog {
  const entries = new Map<string, SettlementLogEntry>();
  return {
    async record(entry) {
      const existing = entries.get(entry.paymentKey);
      if (existing !== undefined) {
        return {
          result: "duplicate",
          report: { paymentKey: entry.paymentKey, first: existing, second: entry },
        };
      }
      entries.set(entry.paymentKey, entry);
      return { result: "ok" };
    },
  };
}

/**
 * The Redis surface the settlement log uses: atomic `SET NX` to record an
 * entry only when no key exists, and `GET` to read back the first entry.
 * Any ioredis-compatible client fits.
 */
export interface RedisSettlementLogClient {
  /** `SET key value NX` - resolves to "OK" on success, null when the key already existed. */
  set(key: string, value: string, mode: "NX"): Promise<"OK" | null>;
  get(key: string): Promise<string | null>;
}

export type RedisSettlementLogOptions = {
  client: RedisSettlementLogClient;
  /** Prefix for every key. Defaults to `"tollway:settlement-log:"`. */
  keyPrefix?: string;
};

const DEFAULT_LOG_KEY_PREFIX = "tollway:settlement-log:";

/**
 * A Redis-backed `SettlementLog`. Every `record` call uses `SET NX` so only
 * the first writer wins the slot. A second writer sees the existing entry and
 * returns a `"duplicate"` report with both references.
 *
 * Values are JSON-encoded `SettlementLogEntry` objects. A value that cannot
 * be parsed (a corrupt or foreign write) is treated as an unknown first entry
 * so the second write still wins, keeping the invariant that a key is never
 * over-written.
 */
export function createRedisSettlementLog(options: RedisSettlementLogOptions): SettlementLog {
  const { client } = options;
  const keyPrefix = options.keyPrefix ?? DEFAULT_LOG_KEY_PREFIX;

  return {
    async record(entry) {
      const key = `${keyPrefix}${entry.paymentKey}`;
      const value = JSON.stringify(entry);
      const result = await client.set(key, value, "NX");
      if (result === "OK") {
        return { result: "ok" };
      }
      // Another writer won the slot. Read what it wrote so we can report both.
      const raw = await client.get(key);
      let first: SettlementLogEntry;
      try {
        const parsed: unknown = raw !== null ? JSON.parse(raw) : null;
        if (
          parsed !== null &&
          typeof parsed === "object" &&
          "paymentKey" in parsed &&
          "ref" in parsed &&
          "settledAt" in parsed &&
          typeof (parsed as { paymentKey: unknown }).paymentKey === "string" &&
          typeof (parsed as { ref: unknown }).ref === "string" &&
          typeof (parsed as { settledAt: unknown }).settledAt === "string"
        ) {
          first = parsed as SettlementLogEntry;
        } else {
          // Corrupt value: use a placeholder so the report still carries both refs.
          first = { paymentKey: entry.paymentKey, ref: "(unreadable)", settledAt: "" };
        }
      } catch {
        first = { paymentKey: entry.paymentKey, ref: "(unreadable)", settledAt: "" };
      }
      return {
        result: "duplicate",
        report: { paymentKey: entry.paymentKey, first, second: entry },
      };
    },
  };
}
