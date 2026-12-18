/**
 * The edge entry point for Workers and other small bundles.
 *
 * It omits local Stellar pre-validation and the offer-receipt extension, so
 * the bundle does not include the Stellar SDK XDR layer or `viem`. Use
 * `@vegaforge/tollway-server` when you need either feature. See
 * docs/runtimes.mdx, and issue #355.
 */

export { createInMemorySettlementCache } from "./cache.js";
export { createHttpFacilitator, createMockFacilitator } from "./facilitator.js";
export {
  createPaywall,
  type DynamicPriceFunction,
  type Gate,
  type GateOutcome,
  type PaywallConfig,
  type PaywallDeps,
  type PaywallGate,
  type TollwayRequest,
} from "./gate.js";
export { renderGateRejection } from "./gate-errors.js";
export {
  encodeHeader,
  PAYMENT_REQUIRED_HEADER,
  PAYMENT_RESPONSE_HEADER,
  PAYMENT_SIGNATURE_HEADER,
} from "./headers.js";
export { readBodyStream } from "./request-body.js";
export {
  type PaywallOptions,
  readBodyWithin,
  responseTooLarge,
  settlementTiming,
  twoPhaseAuthorizer,
} from "./two-phase.js";
