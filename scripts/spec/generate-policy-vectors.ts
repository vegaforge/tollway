import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  type ChannelOpenDecision,
  type ChannelOpenIntent,
  createMemoryQuarantine,
  createPolicyEngine,
  decisionFromTrace,
  type PaymentIntent,
  type PolicyDecision,
  type PolicyTrace,
  PolicyValidationError,
  parsePolicy,
  policyJsonSchema,
  policyTraceSchema,
  type QuarantineInput,
  type ReleaseQuarantineInput,
} from "../../packages/core/src/index.js";

type Event =
  | { kind: "payment" | "attempt"; at: string; intent: PaymentIntent }
  | { kind: "quarantine"; at: string; input: QuarantineInput }
  | { kind: "release"; at: string; input: ReleaseQuarantineInput };

type Spec = {
  name: string;
  why: string;
  policy: unknown;
  history: Event[];
  now: string;
  intent: PaymentIntent;
  channelOpen?: ChannelOpenIntent;
  expectedErrorPath?: string;
};

type Vector = {
  name: string;
  why: string;
  policy: unknown;
  history: Event[];
  now: string;
  request: { intent: PaymentIntent; channelOpen?: ChannelOpenIntent };
  decision?: PolicyDecision;
  trace?: PolicyTrace;
  error?: {
    code: "invalid-policy";
    expectedPath: string;
    issues: Array<{ path: string[]; message: string }>;
  };
  channelOpen?: ChannelOpenDecision;
  quarantine?: { active: unknown; history: unknown[] };
};

type Document = {
  formatVersion: 1;
  source: string;
  schema: string;
  vectors: Vector[];
};

const OUTPUT = fileURLToPath(new URL("../../spec/vectors/policy.json", import.meta.url));
const ASSET = "USDC:GA5Z";
const PAYEE = "GSERVICE";

function pay(overrides: Partial<PaymentIntent> = {}): PaymentIntent {
  return {
    payee: PAYEE,
    resource: "/api/quotes",
    amount: "50",
    asset: ASSET,
    model: "x402",
    ...overrides,
  };
}

function paid(at: string, amount: string, overrides: Partial<PaymentIntent> = {}): Event {
  return { kind: "payment", at, intent: pay({ amount, ...overrides }) };
}

function attempted(at: string): Event {
  return { kind: "attempt", at, intent: pay() };
}

function offset(iso: string, ms: number): string {
  return new Date(Date.parse(iso) + ms).toISOString();
}

function quarantineInput(reason = "under-settled by 10"): QuarantineInput {
  return {
    counterparty: PAYEE,
    reason,
    drift: {
      kind: "under-settled",
      detail: "settled amount was below the last commitment",
      channelId: "channel-vector-1",
    },
  };
}

function buildSpecs(): Spec[] {
  const out: Spec[] = [];

  function add(
    name: string,
    policy: unknown,
    history: Event[],
    now: string,
    why: string,
    intent = pay(),
    channelOpen?: ChannelOpenIntent,
    expectedErrorPath?: string,
  ): void {
    out.push({ name, policy, history, now, why, intent, channelOpen, expectedErrorPath });
  }

  // Daily, weekly and monthly budgets across four time zones.
  const zones = ["UTC", "America/New_York", "Europe/London", "Asia/Tokyo"];
  const periods = [
    ["daily", "daily"],
    ["weekly", "weekly"],
    ["monthly", "monthly"],
  ] as const;

  for (const [key, label] of periods) {
    for (const zone of zones) {
      const policy = {
        policyVersion: 1,
        budgets: { [key]: "100", timezone: zone },
      };
      const slug = zone.toLowerCase().replaceAll("/", "-");
      add(
        `${label}-${slug}-within`,
        policy,
        [paid("2026-06-10T11:55:00Z", "40")],
        "2026-06-10T12:00:00Z",
        `${label} budget in ${zone}: 40 historical plus 50 requested is within 100.`,
      );
      add(
        `${label}-${slug}-exceeded`,
        policy,
        [paid("2026-06-10T11:55:00Z", "60")],
        "2026-06-10T12:00:00Z",
        `${label} budget in ${zone}: 60 historical plus 50 requested exceeds 100.`,
      );
    }
  }

  // Period boundaries where the local calendar differs from UTC.
  const localEdges = [
    ["daily-utc-rollover-utc", "daily", "UTC", "2026-06-10T23:30:00Z", "2026-06-11T00:30:00Z"],
    [
      "daily-local-rollover-new-york",
      "daily",
      "America/New_York",
      "2026-06-11T03:30:00Z",
      "2026-06-11T04:30:00Z",
    ],
    [
      "daily-local-rollover-tokyo",
      "daily",
      "Asia/Tokyo",
      "2026-06-10T14:30:00Z",
      "2026-06-10T15:30:00Z",
    ],
    [
      "weekly-local-rollover-new-york",
      "weekly",
      "America/New_York",
      "2026-06-15T03:30:00Z",
      "2026-06-15T04:30:00Z",
    ],
    [
      "weekly-local-rollover-london",
      "weekly",
      "Europe/London",
      "2026-06-14T22:30:00Z",
      "2026-06-14T23:30:00Z",
    ],
    [
      "monthly-local-rollover-new-york",
      "monthly",
      "America/New_York",
      "2026-07-01T03:30:00Z",
      "2026-07-01T04:30:00Z",
    ],
    [
      "monthly-local-rollover-london",
      "monthly",
      "Europe/London",
      "2026-06-30T22:30:00Z",
      "2026-06-30T23:30:00Z",
    ],
  ] as const;

  for (const [name, period, zone, historyAt, now] of localEdges) {
    add(
      name,
      { policyVersion: 1, budgets: { [period]: "100", timezone: zone } },
      [paid(historyAt, "60")],
      now,
      `The ${period} budget follows the ${zone} local calendar across this UTC boundary.`,
      pay({ amount: "50" }),
    );
  }

  // Spring-forward and fall-back transitions.
  const dst = [
    ["new-york-spring", "America/New_York", "2026-03-08T06:59:00Z", "2026-03-08T07:01:00Z"],
    ["new-york-fall", "America/New_York", "2026-11-01T05:30:00Z", "2026-11-01T06:30:00Z"],
    ["london-spring", "Europe/London", "2026-03-29T00:59:00Z", "2026-03-29T01:01:00Z"],
    ["london-fall", "Europe/London", "2026-10-25T00:30:00Z", "2026-10-25T01:30:00Z"],
  ] as const;

  for (const [name, zone, before, after] of dst) {
    const policy = {
      policyVersion: 1,
      budgets: { daily: "100", timezone: zone },
    };
    add(
      `${name}-at-cap`,
      policy,
      [paid(before, "60")],
      after,
      `The ${zone} local day is tested across this DST transition.`,
      pay({ amount: "40" }),
    );
    add(
      `${name}-over-cap`,
      policy,
      [paid(before, "60")],
      after,
      `The ${zone} daily budget is tested across this DST transition.`,
      pay({ amount: "41" }),
    );
  }

  // Last millisecond of a calendar period and first millisecond of the next.
  const boundaries = [
    ["daily", "daily", "2026-06-10T23:59:59.999Z", "2026-06-11T00:00:00.000Z"],
    ["weekly", "weekly", "2026-06-14T23:59:59.999Z", "2026-06-15T00:00:00.000Z"],
    ["monthly", "monthly", "2026-06-30T23:59:59.999Z", "2026-07-01T00:00:00.000Z"],
  ] as const;

  for (const [name, key, last, next] of boundaries) {
    const policy = { policyVersion: 1, budgets: { [key]: "100", timezone: "UTC" } };
    add(
      `${name}-final-millisecond`,
      policy,
      [paid(offset(last, -1), "60")],
      last,
      `Spend is evaluated in the final millisecond of the UTC ${name} period.`,
      pay({ amount: "41" }),
    );
    add(
      `${name}-first-millisecond-next-period`,
      policy,
      [paid(last, "60")],
      next,
      `The previous ${name} period's spend does not carry into the next period.`,
    );
  }

  // Rolling-window accumulator boundaries. This engine is bucketed and
  // conservative: an event may remain counted for one extra bucket.
  const rollingPolicy = {
    policyVersion: 1,
    budgets: { rolling: { windowSeconds: 60, cap: "100" } },
  };
  for (const [name, elapsed] of [
    ["exact-window-edge", 60_000],
    ["within-final-bucket", 60_500],
    ["one-bucket-expired", 61_000],
  ] as const) {
    const start = "2026-06-10T12:00:00.000Z";
    add(
      `rolling-${name}`,
      rollingPolicy,
      [paid(start, "60")],
      offset(start, elapsed),
      `A 60-second rolling budget is checked ${elapsed}ms after the recorded spend.`,
    );
  }

  // Rate-limit exact edge, scope isolation and attempts counting.
  const rateStart = "2026-06-10T12:00:00.000Z";
  const ratePolicy = {
    policyVersion: 1,
    rateLimit: { windows: [{ windowSeconds: 60, limit: 1 }] },
  };
  add(
    "rate-limit-inclusive-window-edge",
    ratePolicy,
    [paid(rateStart, "1")],
    offset(rateStart, 60_000),
    "A settlement exactly 60 seconds old still counts toward the rate limit.",
  );
  add(
    "rate-limit-one-millisecond-after-edge",
    ratePolicy,
    [paid(rateStart, "1")],
    offset(rateStart, 60_001),
    "A settlement one millisecond older than the window no longer counts.",
  );
  add(
    "rate-limit-global-scope",
    { ...ratePolicy, rateLimit: { ...ratePolicy.rateLimit, scope: "global" } },
    [paid(rateStart, "1", { payee: "GOTHER" })],
    offset(rateStart, 1_000),
    "Global rate limits share one event count across counterparties.",
  );
  add(
    "rate-limit-counterparty-isolation",
    { ...ratePolicy, rateLimit: { ...ratePolicy.rateLimit, scope: "per-counterparty" } },
    [paid(rateStart, "1", { payee: "GOTHER" })],
    offset(rateStart, 1_000),
    "Per-counterparty rate limits do not share counts between payees.",
  );
  add(
    "rate-limit-counts-attempts",
    {
      policyVersion: 1,
      rateLimit: {
        windows: [{ windowSeconds: 60, limit: 1 }],
        count: "attempts",
      },
    },
    [attempted(rateStart)],
    offset(rateStart, 1_000),
    "An attempted request counts when the configured rate-limit mode is attempts.",
  );

  // Per-counterparty caps (the public policy field is perService).
  add(
    "counterparty-lifetime-cap",
    { policyVersion: 1, perService: { [PAYEE]: { cap: "100" } } },
    [paid(rateStart, "60")],
    offset(rateStart, 1_000),
    "The per-counterparty lifetime cap includes previous settlements.",
  );
  add(
    "counterparty-daily-cap",
    { policyVersion: 1, perService: { [PAYEE]: { dailyCap: "100" } } },
    [paid(rateStart, "60")],
    offset(rateStart, 1_000),
    "The per-counterparty daily cap includes same-day settlements.",
  );
  add(
    "counterparty-rolling-cap",
    {
      policyVersion: 1,
      perService: { [PAYEE]: { window: { windowSeconds: 60, cap: "100" } } },
    },
    [paid(rateStart, "60")],
    offset(rateStart, 1_000),
    "The per-counterparty rolling cap includes recent settlements.",
  );

  // perModel currently supports enablement and channel minimum deposits,
  // not a monetary cap per model.
  add(
    "model-enabled",
    { policyVersion: 1, perModel: { x402: { enabled: true } } },
    [],
    rateStart,
    "The x402 settlement model is enabled.",
  );
  add(
    "model-disabled",
    { policyVersion: 1, perModel: { x402: { enabled: false } } },
    [],
    rateStart,
    "The x402 settlement model is disabled.",
  );
  add(
    "channel-deposit-below-minimum",
    { policyVersion: 1, perModel: { "mpp-channel": { minChannelDeposit: "100" } } },
    [],
    rateStart,
    "A channel deposit below the configured minimum is refused.",
    pay({ model: "mpp-channel" }),
    { payee: PAYEE, asset: ASSET, deposit: "99" },
  );
  add(
    "channel-deposit-at-minimum",
    { policyVersion: 1, perModel: { "mpp-channel": { minChannelDeposit: "100" } } },
    [],
    rateStart,
    "A channel deposit equal to the configured minimum is allowed.",
    pay({ model: "mpp-channel" }),
    { payee: PAYEE, asset: ASSET, deposit: "100" },
  );

  // Quarantine is a separate core API, represented separately from the
  // policy decision and trace.
  const quarantineAt = "2026-06-10T12:00:00.000Z";
  add(
    "quarantine-active",
    { policyVersion: 1 },
    [
      {
        kind: "quarantine",
        at: quarantineAt,
        input: quarantineInput(),
      },
    ],
    offset(quarantineAt, 1_000),
    "A counterparty remains quarantined until an audited release.",
  );
  add(
    "quarantine-released",
    { policyVersion: 1 },
    [
      { kind: "quarantine", at: quarantineAt, input: quarantineInput() },
      {
        kind: "release",
        at: offset(quarantineAt, 1_000),
        input: { counterparty: PAYEE, releasedBy: "vector-operator" },
      },
    ],
    offset(quarantineAt, 2_000),
    "A manual release records who released the counterparty.",
  );
  add(
    "quarantine-requarantined",
    { policyVersion: 1 },
    [
      { kind: "quarantine", at: quarantineAt, input: quarantineInput() },
      {
        kind: "release",
        at: offset(quarantineAt, 1_000),
        input: { counterparty: PAYEE, releasedBy: "vector-operator" },
      },
      {
        kind: "quarantine",
        at: offset(quarantineAt, 2_000),
        input: quarantineInput("new reconciliation drift"),
      },
    ],
    offset(quarantineAt, 3_000),
    "A released counterparty can be quarantined again and gets a new audit entry.",
  );

  // Invalid policy documents must fail at engine construction.
  const invalidPolicies: Array<[string, unknown, string]> = [
    ["unsupported-policy-version", { policyVersion: 2 }, "policyVersion"],
    ["unknown-budget-field", { policyVersion: 1, budgets: { dialy: "100" } }, "budgets.dialy"],
    [
      "invalid-time-zone",
      { policyVersion: 1, budgets: { daily: "100", timezone: "Mars/Olympus" } },
      "budgets.timezone",
    ],
    [
      "conflicting-rate-limit-options",
      {
        policyVersion: 1,
        rateLimit: { requestsPerMinute: 2, windows: [{ windowSeconds: 60, limit: 2 }] },
      },
      "rateLimit.windows",
    ],
    [
      "invalid-rate-limit-window",
      { policyVersion: 1, rateLimit: { windows: [{ windowSeconds: 0, limit: 2 }] } },
      "rateLimit.windows.0.windowSeconds",
    ],
    [
      "unsupported-per-model-monetary-cap",
      { policyVersion: 1, perModel: { x402: { cap: "100" } } },
      "perModel.x402.cap",
    ],
  ];

  for (const [name, policy, field] of invalidPolicies) {
    add(
      `invalid-${name}`,
      policy,
      [],
      rateStart,
      `The invalid policy must be rejected; the validation issue should identify ${field}.`,
      pay(),
      undefined,
      field,
    );
  }

  return out;
}

export async function buildPolicyVectors(): Promise<Document> {
  const vectors: Vector[] = [];

  for (const spec of buildSpecs()) {
    const initialAt = spec.history[0]?.at ?? spec.now;
    let clockMs = Date.parse(initialAt);
    if (!Number.isFinite(clockMs)) throw new Error(`Invalid initial time in ${spec.name}`);

    const validation = parsePolicy(spec.policy);
    if (!validation.ok) {
      let thrown: unknown;
      try {
        createPolicyEngine(spec.policy as never, { clock: () => clockMs });
      } catch (error) {
        thrown = error;
      }
      if (!(thrown instanceof PolicyValidationError)) {
        throw new Error(`Expected invalid-policy error for ${spec.name}`, { cause: thrown });
      }
      if (thrown.code !== "invalid-policy") {
        throw new Error(`Expected invalid-policy code for ${spec.name}, got ${thrown.code}`);
      }
      if (
        spec.expectedErrorPath === undefined ||
        !thrown.issues.some((issue) => issue.path.join(".") === spec.expectedErrorPath)
      ) {
        throw new Error(
          `Invalid-policy error for ${spec.name} did not include expected path ${spec.expectedErrorPath ?? "(missing)"}`,
        );
      }
      vectors.push({
        name: spec.name,
        why: spec.why,
        policy: spec.policy,
        history: spec.history,
        now: spec.now,
        request: {
          intent: spec.intent,
          ...(spec.channelOpen ? { channelOpen: spec.channelOpen } : {}),
        },
        error: {
          code: thrown.code,
          expectedPath: spec.expectedErrorPath,
          issues: thrown.issues.map((issue) => ({
            path: [...issue.path],
            message: issue.message,
          })),
        },
      });
      continue;
    }

    const engine = createPolicyEngine(validation.policy, { clock: () => clockMs });
    const quarantine = createMemoryQuarantine({
      now: () => new Date(clockMs).toISOString(),
    });

    for (const event of spec.history) {
      clockMs = Date.parse(event.at);
      if (!Number.isFinite(clockMs)) {
        throw new Error(`Invalid history timestamp in ${spec.name}: ${event.at}`);
      }

      switch (event.kind) {
        case "payment":
          await engine.record(event.intent);
          break;
        case "attempt":
          await engine.recordAttempt?.(event.intent);
          break;
        case "quarantine":
          await quarantine.quarantine(event.input);
          break;
        case "release":
          await quarantine.release(event.input);
          break;
      }
    }

    clockMs = Date.parse(spec.now);
    if (!Number.isFinite(clockMs)) throw new Error(`Invalid evaluation time in ${spec.name}`);

    const trace = await engine.evaluate(spec.intent);
    const checkedTrace = policyTraceSchema.safeParse(trace);
    if (!checkedTrace.success) {
      throw new Error(
        `Engine produced an invalid trace for ${spec.name}: ${checkedTrace.error.message}`,
      );
    }

    const vector: Vector = {
      name: spec.name,
      why: spec.why,
      policy: validation.policy,
      history: spec.history,
      now: spec.now,
      request: {
        intent: spec.intent,
        ...(spec.channelOpen ? { channelOpen: spec.channelOpen } : {}),
      },
      decision: decisionFromTrace(trace),
      trace,
    };

    if (spec.channelOpen) {
      const channelDecision = await engine.evaluateChannelOpen?.(spec.channelOpen);
      if (!channelDecision) {
        throw new Error(`Engine does not support channel-open evaluation for ${spec.name}`);
      }
      vector.channelOpen = channelDecision;
    }

    if (spec.history.some((event) => event.kind === "quarantine" || event.kind === "release")) {
      vector.quarantine = {
        active: (await quarantine.lookup(PAYEE)) ?? null,
        history: [...(await quarantine.history(PAYEE))],
      };
    }

    vectors.push(vector);
  }

  if (vectors.length < 60) {
    throw new Error(`Expected at least 60 policy vectors, generated ${vectors.length}`);
  }

  return {
    formatVersion: 1,
    source: "vegaforge/tollway issue #393",
    schema: "packages/core/schema/policy.schema.json",
    vectors,
  };
}

/** Stable JSON encoding: two-space indentation and a trailing newline. */
export function renderPolicyVectors(document: Document): string {
  const json = JSON.stringify(document, null, 2);
  const compactPaths = json.replace(
    /"path": \[\n((?:\s+"(?:[^"\\\\]|\\\\.)+",?\n)+)\s+\]/g,
    (_match, lines: string) =>
      `"path": [${lines
        .trim()
        .split("\n")
        .map((line) => line.trim().replace(/,$/, ""))
        .join(", ")}]`,
  );
  return `${compactPaths}\n`;
}

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const check = args.length === 1 && args[0] === "--check";
  if (args.length > 0 && !check) {
    throw new Error("Usage: generate-policy-vectors.ts [--check]");
  }

  // Ensure the committed JSON Schema is generated from the same runtime
  // schema used by parsePolicy before writing any vectors.
  const schemaPath = resolve(dirname(OUTPUT), "../../packages/core/schema/policy.schema.json");
  const committedSchema = JSON.parse(await readFile(schemaPath, "utf8"));
  if (JSON.stringify(committedSchema) !== JSON.stringify(policyJsonSchema())) {
    throw new Error(
      "Committed policy JSON Schema is stale; regenerate it from policyJsonSchema().",
    );
  }

  const generated = renderPolicyVectors(await buildPolicyVectors());

  if (check) {
    const existing = await readFile(OUTPUT, "utf8");
    if (existing !== generated) {
      throw new Error(
        "Policy vectors are stale. Run the generator to update spec/vectors/policy.json.",
      );
    }
    process.stdout.write("Policy vectors are up to date.\n");
    return;
  }

  await mkdir(dirname(OUTPUT), { recursive: true });
  await writeFile(OUTPUT, generated, "utf8");
  process.stdout.write(`Wrote ${buildSpecs().length} policy vectors to ${OUTPUT}\n`);
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  main().catch((error: unknown) => {
    process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
    process.exitCode = 1;
  });
}
