/**
 * Decodes the base64 PAYMENT-SIGNATURE header into the JSON payload object.
 * The generator script uses this to record the exact payload TypeScript signed.
 */
export function decodePaymentHeader(header) {
  return JSON.parse(Buffer.from(header, "base64").toString("utf8"));
}
