/**
 * The full gate entry point. Pre-validation and the offer-receipt extension
 * are wired in here; the edge entry omits them to keep Worker bundles small
 * (#355).
 */

import {
  createGate,
  type GateFeatures,
  type InFlightSettlementResult,
  type PaywallConfig,
  type PaywallDeps,
  type PaywallGate,
} from "./gate.js";
import { createOfferReceiptIssuer } from "./offer-receipt.js";
import { checkStellarExactPayment } from "./stellar-static-validation.js";

const features: GateFeatures = {
  prevalidateStellarExactPayment: checkStellarExactPayment,
  createOfferReceipt: createOfferReceiptIssuer,
};

/**
 * Builds the gate from a paywall config. It settles x402 per-request,
 * mpp-charge, and mpp-channel vouchers. See docs/design.md, "Build plan",
 * Phases 1 and 2.
 */
export function createPaywall(config: PaywallConfig, deps: PaywallDeps): PaywallGate {
  return createGate(config, deps, new Map(), features);
}

/** Internal constructor used by route tables to share duplicate coordination. */
export function createPaywallWithInFlight(
  config: PaywallConfig,
  deps: PaywallDeps,
  inFlight: Map<string, Promise<InFlightSettlementResult>>,
): PaywallGate {
  return createGate(config, deps, inFlight, features);
}
