import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "../../../../..");
const pkgDir = process.env.TOLLWAY_WASM_PKG ?? path.resolve(here, "../pkg-node");
const wasmJs = path.join(pkgDir, "tollway_verify_wasm.js");

async function loadWasm() {
  const mod = await import(pathToFileURL(wasmJs).href);
  if (mod.default) {
    await mod.default();
  }
  return mod;
}

function loadJson(rel) {
  return JSON.parse(fs.readFileSync(path.join(repoRoot, rel), "utf8"));
}

function resultShape(result) {
  if (result.valid) return { valid: true };
  const out = { valid: false };
  if (result.kind) out.kind = result.kind;
  if (typeof result.seq === "number" || result.seq === null) out.seq = result.seq;
  return out;
}

test("receipt vectors agree between WASM and expected conformance results", async (t) => {
  if (!fs.existsSync(wasmJs)) {
    t.skip(`build wasm package first: ${wasmJs}`);
    return;
  }
  const wasm = await loadWasm();
  const vectors = loadJson("spec/vectors/receipts.json").vectors;
  for (const vector of vectors) {
    const input = vector.input.signed
      ? { signed: vector.input.signed, keys: vector.input.keys, now: vector.input.now }
      : {
          receipt: { receipt: vector.input.body, signature: vector.input.signature },
          keys: vector.input.keys,
          now: vector.input.now,
        };
    const got = JSON.parse(wasm.verifyReceipt(JSON.stringify(input)));
    assert.equal(got.valid, vector.expected.valid, vector.name);
    if (!vector.expected.valid && vector.expected.reason) {
      assert.equal(got.reason, vector.expected.reason, `${vector.name} reason`);
    }
  }
});

test("receipt-log vectors agree with WASM verifier", async (t) => {
  if (!fs.existsSync(wasmJs)) {
    t.skip(`build wasm package first: ${wasmJs}`);
    return;
  }
  const wasm = await loadWasm();
  const vectors = loadJson("spec/vectors/receipt-log.json").vectors;
  for (const vector of vectors) {
    const got = JSON.parse(
      wasm.verifyLog(
        JSON.stringify({
          entries: vector.entries,
          keys: vector.keys,
          checkpoint: vector.checkpoint,
          logId: vector.logId,
        }),
      ),
    );
    assert.deepEqual(resultShape(got), resultShape(vector.expected), vector.name);
  }
});
