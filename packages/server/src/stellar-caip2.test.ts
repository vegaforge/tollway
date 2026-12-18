import * as upstream from "@x402/stellar";
import { describe, expect, it } from "vitest";
import * as local from "./stellar-caip2.js";

describe("CAIP-2 network ids", () => {
  it("equal the ones @x402/stellar exports", () => {
    expect(local.STELLAR_PUBNET_CAIP2).toBe(upstream.STELLAR_PUBNET_CAIP2);
    expect(local.STELLAR_TESTNET_CAIP2).toBe(upstream.STELLAR_TESTNET_CAIP2);
    expect(local.STELLAR_WILDCARD_CAIP2).toBe(upstream.STELLAR_WILDCARD_CAIP2);
  });
});

describe("Stellar address checks", () => {
  const destinations = [
    "GDVEU3DD4KOFECV66VIHWEZOYX4ZKR3WV27L464SIIPOU2IUI3JCZA57",
    "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
    "MA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSG47",
    "not-an-address",
    "G",
    "",
  ];
  const assets = [
    "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
    "GDVEU3DD4KOFECV66VIHWEZOYX4ZKR3WV27L464SIIPOU2IUI3JCZA57",
    "native",
    "",
  ];

  it("accept the same destination addresses as @x402/stellar", () => {
    for (const address of destinations) {
      expect(local.isStellarDestinationAddress(address), address).toBe(
        upstream.validateStellarDestinationAddress(address),
      );
    }
  });

  it("accept the same asset addresses as @x402/stellar", () => {
    for (const address of assets) {
      expect(local.isStellarAssetAddress(address), address).toBe(
        upstream.validateStellarAssetAddress(address),
      );
    }
  });
});
