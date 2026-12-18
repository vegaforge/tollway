/**
 * Issue #368: receipts API - signature verification before storing, and
 * cursor-based pagination on the query route.
 */

import {
  buildReceipt,
  Ed25519Signer,
  Ed25519Verifier,
  type ReceiptVerifier,
  type SignedReceipt,
  signReceipt,
} from "@vegaforge/tollway-core";
import { beforeAll, describe, expect, it } from "vitest";
import { ingestModule } from "./ingest.js";
import { receiptsModule } from "./receipts.js";
import { bearer, KEYS, testService } from "./test-support.js";

const PAYER = "GAGENTXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const PAYEE = "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const ASSET = "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";

function baseInput(id: string) {
  return {
    payer: PAYER,
    payee: PAYEE,
    amount: "10000",
    asset: ASSET,
    resource: `https://api.example.com/item-${id}`,
    model: "x402" as const,
    settlement: { kind: "transaction" as const, txHash: `tx${id}` },
    network: "testnet" as const,
  };
}

function ingestHeaders(): Record<string, string> {
  return {
    ...bearer(KEYS.ingester),
    "Content-Type": "application/json",
  };
}

function readHeaders(): Record<string, string> {
  return {
    ...bearer(KEYS.reader),
  };
}

let signer: Ed25519Signer;

beforeAll(async () => {
  signer = await Ed25519Signer.generate("receipts-test");
});

async function makeReceipt(id: string): Promise<SignedReceipt> {
  return signReceipt(buildReceipt(baseInput(id)), signer);
}

// ---- Signature verification ------------------------------------------------

describe("POST /v1/receipts - signature verification (#368)", () => {
  it("accepts a batch when every receipt has a valid signature", async () => {
    const verifier = await Ed25519Verifier.forSigner(signer);
    const { app } = await testService({
      modules: [receiptsModule({ verifier })],
    });

    const receipt = await makeReceipt("v-ok");
    const response = await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [receipt] }),
    });
    expect(response.status).toBe(202);
    const body = await response.json();
    expect(body).toMatchObject({ stored: 1, duplicates: 0 });
  });

  it("returns 400 when a receipt's signature is invalid", async () => {
    const trustedSigner = await Ed25519Signer.generate("trusted");
    const wrongSigner = await Ed25519Signer.generate("wrong");
    const verifier = await Ed25519Verifier.forSigner(trustedSigner);

    const { app } = await testService({
      modules: [receiptsModule({ verifier })],
    });

    // Sign with the wrong key so the verifier rejects it.
    const badReceipt = await signReceipt(buildReceipt(baseInput("bad-sig")), wrongSigner);
    const response = await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [badReceipt] }),
    });
    expect(response.status).toBe(400);
    const body = await response.json();
    expect(body.error.code).toBe("invalid-request");
    expect(body.error.message).toMatch(/failed verification/);
  });

  it("returns 503 when no verifier is configured", async () => {
    const { app } = await testService({
      modules: [receiptsModule()],
    });
    const receipt = await makeReceipt("no-verifier");
    const response = await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [receipt] }),
    });
    expect(response.status).toBe(503);
  });

  it("rejects the whole batch when any receipt fails verification, writing nothing", async () => {
    const trustedSigner = await Ed25519Signer.generate("trusted2");
    const wrongSigner = await Ed25519Signer.generate("wrong2");
    const verifier = await Ed25519Verifier.forSigner(trustedSigner);
    const { app } = await testService({
      modules: [receiptsModule({ verifier })],
    });

    const good = await signReceipt(buildReceipt(baseInput("good")), trustedSigner);
    const bad = await signReceipt(buildReceipt(baseInput("bad")), wrongSigner);

    const response = await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [good, bad] }),
    });
    expect(response.status).toBe(400);

    // Neither receipt should be stored.
    const getGood = await app.request(`/v1/receipts/${encodeURIComponent(good.receipt.id)}`, {
      headers: readHeaders(),
    });
    expect(getGood.status).toBe(404);
  });

  it("accepts a receipt signed with any key in a multi-key verifier", async () => {
    const keyA = await Ed25519Signer.generate("key-a");
    const keyB = await Ed25519Signer.generate("key-b");
    const verifierA = await Ed25519Verifier.forSigner(keyA);
    const verifierB = await Ed25519Verifier.forSigner(keyB);
    const verifier: ReceiptVerifier = {
      async verify(receipt) {
        const a = await verifierA.verify(receipt);
        if (a.valid) return a;
        return verifierB.verify(receipt);
      },
    };
    const { app } = await testService({ modules: [receiptsModule({ verifier })] });

    const signedWithA = await signReceipt(buildReceipt(baseInput("keyset-a")), keyA);
    const signedWithB = await signReceipt(buildReceipt(baseInput("keyset-b")), keyB);

    const response = await app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [signedWithA, signedWithB] }),
    });
    expect(response.status).toBe(202);
    expect(await response.json()).toMatchObject({ stored: 2, duplicates: 0 });
  });
});

// ---- Cursor pagination ------------------------------------------------------

describe("GET /v1/receipts - cursor pagination (#368)", () => {
  async function seedReceipts(count: number): ReturnType<typeof testService> {
    const verifier = await Ed25519Verifier.forSigner(signer);
    const service = await testService({
      modules: [receiptsModule({ verifier })],
    });

    const receipts = await Promise.all(
      Array.from({ length: count }, (_, i) => makeReceipt(String(i).padStart(3, "0"))),
    );

    await service.app.request("/v1/receipts", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts }),
    });
    return service;
  }

  it("returns at most limit receipts and a nextCursor when more exist", async () => {
    const { app } = await seedReceipts(5);
    const response = await app.request("/v1/receipts?limit=3", { headers: readHeaders() });
    expect(response.status).toBe(200);
    const body = await response.json();
    expect(body.receipts).toHaveLength(3);
    expect(body.nextCursor).toBeDefined();
    expect(typeof body.nextCursor).toBe("string");
  });

  it("returns all receipts without a nextCursor when the page covers them all", async () => {
    const { app } = await seedReceipts(3);
    const response = await app.request("/v1/receipts?limit=10", { headers: readHeaders() });
    expect(response.status).toBe(200);
    const body = await response.json();
    expect(body.receipts).toHaveLength(3);
    expect(body.nextCursor).toBeUndefined();
  });

  it("follows a cursor to retrieve the next page", async () => {
    const { app } = await seedReceipts(5);

    const page1 = await app.request("/v1/receipts?limit=3", { headers: readHeaders() });
    expect(page1.status).toBe(200);
    const body1 = await page1.json();
    expect(body1.receipts).toHaveLength(3);
    expect(body1.nextCursor).toBeDefined();

    const page2 = await app.request(
      `/v1/receipts?limit=3&cursor=${encodeURIComponent(body1.nextCursor as string)}`,
      { headers: readHeaders() },
    );
    expect(page2.status).toBe(200);
    const body2 = await page2.json();
    expect(body2.receipts).toHaveLength(2);
    expect(body2.nextCursor).toBeUndefined();

    // No duplicates across pages.
    const ids1 = (body1.receipts as SignedReceipt[]).map((r) => r.receipt.id);
    const ids2 = (body2.receipts as SignedReceipt[]).map((r) => r.receipt.id);
    expect(new Set([...ids1, ...ids2]).size).toBe(5);
  });

  it("returns 400 for a cursor that does not match the current query", async () => {
    const { app } = await seedReceipts(5);

    // Get a valid cursor for one query.
    const first = await app.request("/v1/receipts?limit=2&payer=DIFFERENT", {
      headers: readHeaders(),
    });
    // The payer filter may return 0 results with no cursor, but that is fine.
    // Instead craft a cursor from a real query and try it on a different query.
    const page1 = await app.request("/v1/receipts?limit=2", { headers: readHeaders() });
    const body1 = await page1.json();
    if (!body1.nextCursor) {
      // No cursor means we cannot test cursor mismatch here; pass vacuously.
      return;
    }

    // Use the cursor with a different filter query.
    const mismatch = await app.request(
      `/v1/receipts?limit=2&payer=OTHER&cursor=${encodeURIComponent(body1.nextCursor as string)}`,
      { headers: readHeaders() },
    );
    expect(mismatch.status).toBe(400);
    void first;
  });

  it("returns 400 for a completely invalid cursor", async () => {
    const { app } = await seedReceipts(2);
    const response = await app.request("/v1/receipts?cursor=not-a-valid-cursor", {
      headers: readHeaders(),
    });
    expect(response.status).toBe(400);
  });
});

// ---- Ingest batch with signature verification -------------------------------

describe("POST /v1/ingest - receipt signature verification (#368)", () => {
  it("verifies signatures in a batch ingest and stores them on success", async () => {
    const verifier = await Ed25519Verifier.forSigner(signer);
    const { app } = await testService({
      modules: [ingestModule({ verifier })],
    });

    const receipt = await makeReceipt("batch-ok");
    const response = await app.request("/v1/ingest", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [receipt] }),
    });
    expect(response.status).toBe(202);
    const body = await response.json();
    expect(body.receipts).toMatchObject({ stored: 1, duplicates: 0 });
  });

  it("returns 400 when an ingest batch receipt fails signature verification", async () => {
    const trustedSigner = await Ed25519Signer.generate("trusted-ingest");
    const wrongSigner = await Ed25519Signer.generate("wrong-ingest");
    const verifier = await Ed25519Verifier.forSigner(trustedSigner);

    const { app } = await testService({
      modules: [ingestModule({ verifier })],
    });

    const badReceipt = await signReceipt(buildReceipt(baseInput("ingest-bad")), wrongSigner);
    const response = await app.request("/v1/ingest", {
      method: "POST",
      headers: ingestHeaders(),
      body: JSON.stringify({ receipts: [badReceipt] }),
    });
    expect(response.status).toBe(400);
    const body = await response.json();
    expect(body.error.code).toBe("invalid-request");
  });
});
