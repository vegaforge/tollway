import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { z } from "zod";

/**
 * A deterministic x402 V2 facilitator for integration tests in any language.
 * It checks shape, never signatures, holds no keys and never touches a chain.
 * The nonce, payer and transaction values mirror the offline fake in
 * packages/server/src/facilitator.ts and hash.ts so the two agree.
 */

export const faultModes = [
  "none",
  "verify-reject",
  "settle-fail",
  "settle-timeout",
  "settle-invalid-body",
  "unsupported-network",
] as const;

export type FaultMode = (typeof faultModes)[number];

export type MockFacilitatorConfig = {
  network: string;
  fault: FaultMode;
  settleDelayMs: number;
};

export type RecordedCall = {
  id: number;
  at: string;
  method: string;
  path: string;
  fault: FaultMode;
  status: number;
  request: unknown;
  response: unknown;
};

export type MockFacilitatorApp = {
  handle(request: IncomingMessage, response: ServerResponse): Promise<void>;
  calls(): RecordedCall[];
  clearCalls(): void;
  config(): MockFacilitatorConfig;
};

const MAX_BODY_BYTES = 1024 * 1024;
const DEFAULT_DELAY_MS = 10_000;
const FAULT_HEADER = "x-mock-facilitator-fault";
const DELAY_HEADER = "x-mock-facilitator-delay-ms";

const faultSchema = z.enum(faultModes);

const requestSchema = z.object({
  paymentPayload: z
    .object({
      x402Version: z.number().int().optional(),
      accepted: z
        .object({
          network: z.string().min(1),
          resource: z.string().optional(),
          scheme: z.string().optional(),
          asset: z.string().optional(),
          amount: z.string().optional(),
          payTo: z.string().optional(),
        })
        .passthrough()
        .optional(),
      payload: z.object({ transaction: z.string().min(1) }).passthrough(),
    })
    .passthrough(),
  paymentRequirements: z
    .object({
      network: z.string().min(1),
      resource: z.string().optional(),
      scheme: z.string().optional(),
      asset: z.string().optional(),
      amount: z.string().optional(),
      payTo: z.string().optional(),
    })
    .passthrough(),
});

const controlSchema = z.object({
  fault: faultSchema.optional(),
  settleDelayMs: z.number().int().min(0).max(60_000).optional(),
  clearCalls: z.boolean().optional(),
});

/** Refuse mainnet at startup. Only the test network may be configured. */
export function resolveNetwork(value: string | undefined): string {
  const network = (value ?? "stellar:testnet").trim();
  if (network === "mainnet" || network === "pubnet" || network === "stellar:pubnet") {
    throw new Error("mock facilitator refuses to start with a mainnet network");
  }
  if (network !== "stellar:testnet" && network !== "stellar:*") {
    throw new Error(`mock facilitator only supports stellar:testnet or stellar:*, got ${network}`);
  }
  return network;
}

export function configFromEnv(env: NodeJS.ProcessEnv): MockFacilitatorConfig {
  const fault = faultSchema.parse(env.MOCK_FACILITATOR_FAULT ?? "none");
  const rawDelay = env.MOCK_FACILITATOR_SETTLE_DELAY_MS ?? String(DEFAULT_DELAY_MS);
  const settleDelayMs = Number(rawDelay);
  if (!Number.isInteger(settleDelayMs) || settleDelayMs < 0 || settleDelayMs > 60_000) {
    throw new Error("MOCK_FACILITATOR_SETTLE_DELAY_MS must be an integer from 0 to 60000");
  }
  return { network: resolveNetwork(env.MOCK_FACILITATOR_NETWORK), fault, settleDelayMs };
}

function fnv1a(input: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

function mockHex(input: string, length = 64): string {
  let out = "";
  let round = 0;
  while (out.length < length) {
    out += fnv1a(`${input}:${round}`).toString(16).padStart(8, "0");
    round++;
  }
  return out.slice(0, length);
}

function mockAccount(seed: string): string {
  return `G${mockHex(seed, 55).toUpperCase()}`;
}

async function readBody(request: IncomingMessage): Promise<string> {
  let size = 0;
  const chunks: Buffer[] = [];
  for await (const chunk of request) {
    const buffer = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
    size += buffer.length;
    if (size > MAX_BODY_BYTES) {
      throw new Error("request body too large");
    }
    chunks.push(buffer);
  }
  return Buffer.concat(chunks).toString("utf8");
}

function send(response: ServerResponse, status: number, body: unknown): void {
  const text = JSON.stringify(body);
  response.writeHead(status, {
    "content-type": "application/json; charset=utf-8",
    "content-length": Buffer.byteLength(text),
    "cache-control": "no-store",
  });
  response.end(text);
}

function faultFrom(request: IncomingMessage, current: FaultMode): FaultMode | undefined {
  const header = request.headers[FAULT_HEADER];
  if (header === undefined) {
    return current;
  }
  const value = Array.isArray(header) ? header[0] : header;
  const parsed = faultSchema.safeParse(value);
  return parsed.success ? parsed.data : undefined;
}

function delayFrom(request: IncomingMessage, current: number): number | undefined {
  const header = request.headers[DELAY_HEADER];
  if (header === undefined) {
    return current;
  }
  const value = Array.isArray(header) ? header[0] : header;
  const parsed = z.coerce.number().int().min(0).max(60_000).safeParse(value);
  return parsed.success ? parsed.data : undefined;
}

export function createApp(initial: MockFacilitatorConfig): MockFacilitatorApp {
  const state: MockFacilitatorConfig = { ...initial };
  const history: RecordedCall[] = [];
  let nextId = 1;

  function record(
    request: IncomingMessage,
    path: string,
    fault: FaultMode,
    status: number,
    body: unknown,
    response: unknown,
  ): void {
    history.push({
      id: nextId++,
      at: new Date().toISOString(),
      method: request.method ?? "GET",
      path,
      fault,
      status,
      request: body,
      response,
    });
  }

  async function handle(request: IncomingMessage, response: ServerResponse): Promise<void> {
    const path = (request.url ?? "/").split("?")[0] ?? "/";
    const method = request.method ?? "GET";

    if (path === "/healthz" && method === "GET") {
      send(response, 200, { status: "ok" });
      return;
    }
    if (path === "/_calls" && method === "GET") {
      send(response, 200, { calls: [...history] });
      return;
    }
    if (path === "/_calls" && method !== "GET") {
      send(response, 405, { error: { code: "read-only", message: "/_calls is read-only" } });
      return;
    }
    if (path === "/_control" && method !== "POST") {
      send(response, 405, { error: { code: "method-not-allowed", message: "POST required" } });
      return;
    }

    let rawBody: unknown;
    if (method === "POST") {
      try {
        rawBody = JSON.parse(await readBody(request)) as unknown;
      } catch (error) {
        const message = error instanceof Error ? error.message : "invalid JSON";
        send(response, 400, { error: { code: "payment-malformed", message } });
        return;
      }
    }

    if (path === "/_control") {
      const parsed = controlSchema.safeParse(rawBody);
      if (!parsed.success) {
        send(response, 400, {
          error: { code: "invalid-control", message: "invalid control request" },
        });
        return;
      }
      if (parsed.data.fault !== undefined) {
        state.fault = parsed.data.fault;
      }
      if (parsed.data.settleDelayMs !== undefined) {
        state.settleDelayMs = parsed.data.settleDelayMs;
      }
      if (parsed.data.clearCalls === true) {
        history.length = 0;
      }
      send(response, 200, {
        fault: state.fault,
        settleDelayMs: state.settleDelayMs,
        recordedCalls: history.length,
      });
      return;
    }

    const fault = faultFrom(request, state.fault);
    if (fault === undefined) {
      send(response, 400, {
        error: { code: "invalid-fault", message: `unknown ${FAULT_HEADER} value` },
      });
      return;
    }
    const delay = delayFrom(request, state.settleDelayMs);
    if (delay === undefined) {
      send(response, 400, {
        error: { code: "invalid-delay", message: `unknown ${DELAY_HEADER} value` },
      });
      return;
    }

    if (path === "/supported" && method === "GET") {
      const network = fault === "unsupported-network" ? "stellar:unsupported" : state.network;
      const body = {
        kinds: [
          {
            x402Version: 2,
            scheme: "exact",
            network,
            extra: { areFeesSponsored: true },
          },
        ],
        extensions: [],
        signers: {},
      };
      record(request, path, fault, 200, undefined, body);
      send(response, 200, body);
      return;
    }

    if ((path === "/verify" || path === "/settle") && method === "POST") {
      const parsed = requestSchema.safeParse(rawBody);
      if (!parsed.success) {
        send(response, 400, {
          error: { code: "payment-malformed", message: "invalid facilitator request" },
        });
        return;
      }
      const { paymentPayload, paymentRequirements } = parsed.data;
      const transaction = paymentPayload.payload.transaction;
      const network = paymentRequirements.network;
      const resource =
        paymentRequirements.resource ?? paymentPayload.accepted?.resource ?? "mock-resource";
      const nonce = mockHex(transaction, 32);
      const payer = mockAccount(transaction);

      if (path === "/verify") {
        const body =
          fault === "verify-reject"
            ? { isValid: false, invalidReason: "verify rejected by mock" }
            : fault === "unsupported-network"
              ? { isValid: false, invalidReason: "unsupported network" }
              : { isValid: true, payer, nonce };
        record(request, path, fault, 200, parsed.data, body);
        send(response, 200, body);
        return;
      }

      const body =
        fault === "settle-invalid-body"
          ? { success: "yes", transaction: 42 }
          : fault === "settle-fail"
            ? { success: false, errorReason: "settle failed by mock", network, payer }
            : fault === "unsupported-network"
              ? { success: false, errorReason: "unsupported network", network }
              : { success: true, transaction: mockHex(`${nonce}:${resource}`), network, payer };
      record(request, path, fault, 200, parsed.data, body);
      if (fault === "settle-timeout") {
        await new Promise((resolve) => setTimeout(resolve, delay));
      }
      send(response, 200, body);
      return;
    }

    send(response, 404, { error: { code: "not-found", message: `no route ${method} ${path}` } });
  }

  return {
    handle,
    calls: () => [...history],
    clearCalls: () => {
      history.length = 0;
    },
    config: () => ({ ...state }),
  };
}

export function createMockServer(config: MockFacilitatorConfig): {
  server: Server;
  app: MockFacilitatorApp;
} {
  const app = createApp(config);
  const server = createServer((request, response) => {
    void app.handle(request, response).catch((error: unknown) => {
      if (response.headersSent) {
        response.destroy();
        return;
      }
      const message = error instanceof Error ? error.message : "internal error";
      send(response, 500, { error: { code: "mock-facilitator-error", message } });
    });
  });
  return { server, app };
}

export function listen(
  server: Server,
  host: string,
  port: number,
): Promise<{ address: string; close: () => Promise<void> }> {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, host, () => {
      const address = server.address();
      if (address === null || typeof address === "string") {
        reject(new Error("mock facilitator did not bind a TCP port"));
        return;
      }
      resolve({
        address: `http://${host}:${address.port}`,
        close: () =>
          new Promise((done, fail) => {
            server.close((error) => (error ? fail(error) : done()));
          }),
      });
    });
  });
}
