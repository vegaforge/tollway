import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

/** Compares what the gate and the client reported for one cell of the matrix. */
const [gateFile = "", clientFile = "", facilitatorUrl = ""] = process.argv.slice(2);

const readLines = (file: string) =>
  readFileSync(file, "utf8")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
const sha256 = (value: string) => createHash("sha256").update(value).digest("hex");

const served = readLines(gateFile).slice(1);
const paid = readLines(clientFile);
const bodies = [{ quote: "ok" }, { sha256: sha256("prompt a") }, { sha256: sha256("prompt b") }];

assert.equal(paid.length, bodies.length, "expected one client report per request");
assert.equal(served.length, bodies.length, "expected one gate receipt per request");
for (const [index, body] of bodies.entries()) {
  assert.equal(paid[index].status, 200);
  assert.deepEqual(JSON.parse(paid[index].body), body);
  assert.deepEqual(paid[index].receipt, served[index].receipt, "the two receipts differ");
}
assert.notEqual(
  paid[1].receipt.receipt.resource,
  paid[2].receipt.receipt.resource,
  "receipts are not bound to the request body",
);

const { settled } = (await (await fetch(`${facilitatorUrl}/settled`)).json()) as {
  settled: string[];
};
assert.equal(new Set(settled).size, bodies.length, "expected one settlement per paid request");
assert.equal(settled.length, bodies.length, "a payment settled more than once");
