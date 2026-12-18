import { enumSchema, type MppChannelPayment } from "@vegaforge/tollway-core";
import { Credential } from "mppx";
import { z } from "zod";

/** The wire shape of an MPP channel credential payload, as `@stellar/mpp` 0.7 defines it. */
const channelPayloadSchema = z.strictObject({
  action: enumSchema(["voucher", "close"]),
  amount: z.string().regex(/^[1-9][0-9]*$/, "amount must be a positive integer string"),
  signature: z.string().regex(/^[0-9a-fA-F]{128}$/, "signature must be 128 hex characters"),
});

/** A Stellar contract address: `C` followed by 55 base32 characters. */
export const CONTRACT_ADDRESS = /^C[A-Z2-7]{55}$/;

/**
 * Decodes an `Authorization: Payment ...` credential for the `stellar/channel`
 * method into an `MppChannelPayment` from `@vegaforge/tollway-core`. Nothing
 * is trusted yet: the handler's `verify` checks that this server issued the
 * challenge.
 *
 * Kept apart from `mpp-channel.ts` so the gate can parse credentials without
 * pulling `@stellar/mpp` and the Stellar SDK into an edge bundle.
 */
export function parseMppChannelCredential(
  credential: string,
):
  | { ok: true; payment: MppChannelPayment }
  | { ok: false; kind: "not-channel" | "invalid-channel"; reason: string } {
  let decoded: Credential.Credential;
  try {
    decoded = Credential.deserialize(credential);
  } catch (error) {
    return {
      ok: false,
      kind: "not-channel",
      reason: `malformed mpp credential: ${errorMessage(error)}`,
    };
  }
  const { challenge } = decoded;
  if (challenge.method !== "stellar" || challenge.intent !== "channel") {
    return {
      ok: false,
      kind: "not-channel",
      reason: `mpp credential is for ${challenge.method}/${challenge.intent}, not stellar/channel`,
    };
  }
  const channelId = challenge.request.channel;
  if (typeof channelId !== "string" || !CONTRACT_ADDRESS.test(channelId)) {
    return {
      ok: false,
      kind: "invalid-channel",
      reason: "mpp channel challenge does not name a channel contract",
    };
  }
  const payload = channelPayloadSchema.safeParse(decoded.payload);
  if (!payload.success) {
    return {
      ok: false,
      kind: "invalid-channel",
      reason: `invalid mpp channel payload: ${payload.error.issues.map((issue) => issue.message).join("; ")}`,
    };
  }
  return {
    ok: true,
    payment: {
      model: "mpp-channel",
      channelId,
      cumulativeAmount: payload.data.amount,
      signature: payload.data.signature.toLowerCase(),
      action: payload.data.action,
      credential,
    },
  };
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
