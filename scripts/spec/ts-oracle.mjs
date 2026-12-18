/**
 * JSON-lines TypeScript oracle for cross-language differential tests (#428).
 *
 * Reads one JSON request per line on stdin and writes one JSON response per
 * line on stdout. Uses zero extra npm dependencies; imports the built
 * `@vegaforge/tollway-core` ESM output directly.
 *
 * Supported operations:
 * - `canonicalize`: `{ op, value }` -> `{ ok, result }`
 * - `hash_offer`: `{ op, offer }` -> `{ ok, result }`
 * - `verify`: `{ op, signed, keys, keyKind?, now? }` -> `{ ok, result }`
 * - `policy_decide`: `{ op, policy, history, now, intent }` -> `{ ok, result }`
 */

import { createInterface } from "node:readline";
import {
  canonicalJson,
  createKeySetVerifier,
  createPolicyEngine,
  EcdsaP256Verifier,
  Ed25519Verifier,
  hashOffer,
  PolicyValidationError,
  TollwayError,
  verifyReceipt,
} from "../../packages/core/dist/index.js";

function buildVerifier(keys, keyKind) {
  if (keyKind === "es256") {
    return new EcdsaP256Verifier(keys);
  }
  if (keyKind === "keyset") {
    return createKeySetVerifier({ document: keys });
  }
  return new Ed25519Verifier(keys);
}

async function handleRequest(req) {
  switch (req.op) {
    case "canonicalize": {
      const result = canonicalJson(req.value);
      return { ok: true, result };
    }
    case "hash_offer": {
      const result = await hashOffer(req.offer);
      return { ok: true, result };
    }
    case "verify": {
      const verifier = buildVerifier(req.keys ?? {}, req.keyKind ?? "ed25519");
      const options = req.now === undefined || req.now === null ? {} : { now: Date.parse(req.now) };
      const result = await verifyReceipt(req.signed, verifier, options);
      return { ok: true, result };
    }
    case "policy_decide": {
      const history = Array.isArray(req.history) ? req.history : [];
      let currentNow = history.length > 0 ? Date.parse(history[0].at) : Date.parse(req.now);
      const engine = createPolicyEngine(req.policy, { clock: () => currentNow });
      for (const event of history) {
        currentNow = Date.parse(event.at);
        if (event.kind === "payment") {
          await engine.record(event.intent);
        } else if (event.kind === "attempt") {
          await engine.recordAttempt?.(event.intent);
        }
      }
      currentNow = Date.parse(req.now);
      const decision = await engine.check(req.intent);
      return { ok: true, result: decision };
    }
    default:
      return { ok: false, code: "unknown-op", error: `unknown op: ${String(req.op)}` };
  }
}

const rl = createInterface({ input: process.stdin, crlfDelay: Number.POSITIVE_INFINITY });

for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  let response;
  try {
    const req = JSON.parse(trimmed);
    response = await handleRequest(req);
  } catch (error) {
    if (error instanceof PolicyValidationError) {
      response = { ok: false, code: "invalid-policy", error: error.message };
    } else if (error instanceof TollwayError) {
      response = { ok: false, code: error.code, error: error.message };
    } else {
      response = {
        ok: false,
        code: "error",
        error: error instanceof Error ? error.message : String(error),
      };
    }
  }
  process.stdout.write(`${JSON.stringify(response)}\n`);
}
