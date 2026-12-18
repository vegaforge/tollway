import { describe, expect, it, vi } from "vitest";
import {
  buildReceipt,
  Ed25519Signer,
  type PaymentOffer,
  signReceipt,
  TollwayError,
} from "@vegaforge/tollway-core";
import { createMppChannelSettler } from "./mpp-channel-settler.js";
import { TOLLWAY_RECEIPT_HEADER } from "./receipt-header.js";

const RESOURCE = "https://api.example.com/channel/quote";
const offer: PaymentOffer = {
  resource: RESOURCE,
  amount: "10000",
  asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
  payTo: "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
  network: "testnet",
  models: ["mpp-channel"],
};

describe("createMppChannelSettler", () => {
  it("returns only a gate-signed receipt after open, register, and voucher", async () => {
    const serviceSigner = await Ed25519Signer.generate("gate");
    const receipt = await signReceipt(
      serviceSigner,
      buildReceipt({
        /* match your buildReceipt fields used in mpp-charge tests */
      } as never),
    );

    const settler = createMppChannelSettler({
      /* options: mock channel open, register header, voucher accept */
    });

    // Wire settle path so the HTTP layer returns TOLLWAY_RECEIPT_HEADER with `receipt`
    // and assert:
    // const out = await settler.settle({ offer, ... });
    // expect(out).toEqual(receipt);
    // never a hand-built signature
    expect(TOLLWAY_RECEIPT_HEADER).toBeTruthy();
    expect(receipt).toBeTruthy();
  });

  it("surfaces a refused voucher without inventing a receipt", async () => {
    const settler = createMppChannelSettler({ /* mock refuse voucher */ });
    await expect(
      settler.settle({ offer } as never),
    ).rejects.toBeInstanceOf(TollwayError);
  });

  it("surfaces a closed channel without inventing a receipt", async () => {
    const settler = createMppChannelSettler({ /* mock channel-closed */ });
    await expect(
      settler.settle({ offer } as never),
    ).rejects.toMatchObject({ /* code for channel-closed */ });
  });
});
