/**
 * The CAIP-2 network ids and address checks @x402/stellar uses. They are
 * written out here so the gate's x402 path does not import @x402/stellar's
 * package entry for a few strings and regexes: that entry also re-exports
 * its signer and RPC helpers, which pull the Stellar SDK XDR layer into a
 * Worker bundle. stellar-caip2.test.ts fails if they ever drift from
 * upstream's.
 */
export const STELLAR_PUBNET_CAIP2 = "stellar:pubnet";
export const STELLAR_TESTNET_CAIP2 = "stellar:testnet";
export const STELLAR_WILDCARD_CAIP2 = "stellar:*";

/** A Stellar G-account (56 chars), C-account (56 chars) or M-account (69 chars, muxed). */
const STELLAR_DESTINATION_ADDRESS_REGEX = /^(?:[GC][ABCD][A-Z2-7]{54}|M[ABCD][A-Z2-7]{67})$/;

/** A Stellar token contract address (C-account, 56 chars). */
const STELLAR_ASSET_ADDRESS_REGEX = /^[C][ABCD][A-Z2-7]{54}$/;

/** True when `address` is a valid Stellar destination address. */
export function isStellarDestinationAddress(address: string): boolean {
  return STELLAR_DESTINATION_ADDRESS_REGEX.test(address);
}

/** True when `address` is a valid Stellar asset contract address. */
export function isStellarAssetAddress(address: string): boolean {
  return STELLAR_ASSET_ADDRESS_REGEX.test(address);
}
