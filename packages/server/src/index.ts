/**
 * @vegaforge/tollway-server
 *
 * The service-side gate that charges agents, framework agnostic. Framework
 * adapters (Express, Fastify, Next, Hono) wrap the gate; this package owns
 * the payment logic. See docs/design.md, "Architecture" (service side).
 */

export {
  createInMemorySettlementCache,
  createRedisSettlementCache,
  type InMemorySettlementCacheOptions,
  type LockingSettlementCache,
  type RedisLikeClient,
  type RedisSettlementCacheOptions,
  type SettlementCache,
  type SettlementEntry,
  type SettlementLock,
} from "./cache.js";
export {
  type ChannelEvaluationReport,
  type ChannelResolveOutcome,
  type ChannelSettleOutcome,
  type ChannelSettler,
  type ChannelSettlerOptions,
  createChannelSettler,
  type SettlementTriggers,
  validateSettlementTriggers,
} from "./channel-settlement.js";
export {
  type AcceptedVoucher,
  acceptedVoucherSchema,
  type ChannelRecord,
  type ChannelSettlementRecord,
  type ChannelStatus,
  type ChannelStore,
  type CloseRateGuard,
  type CloseRateLimit,
  channelRecordSchema,
  channelStatuses,
  createInMemoryChannelStore,
  createInMemoryCloseRateGuard,
} from "./channel-store.js";
export {
  assertWatchtowerRefundWindow,
  type ChannelDispute,
  type ChannelLoss,
  type ChannelWatchRegistry,
  type ChannelWatchRpc,
  type ChannelWatchSettlement,
  type ChannelWatchtower,
  type CreateChannelWatchtowerOptions,
  createChannelSettlerWatchSettlement,
  createChannelStoreWatchRegistry,
  createChannelWatchtower,
  createStellarChannelWatchRpc,
  type WatchtowerChannel,
  type WatchtowerCursorMap,
  type WatchtowerCursorStore,
} from "./channel-watchtower.js";
export {
  type DiscoveryCatalogue,
  type DiscoveryDeclaration,
  listDiscoveryResources,
} from "./discovery.js";
export {
  createHttpFacilitator,
  createMockFacilitator,
  DEFAULT_MAX_TIMEOUT_SECONDS,
  type FacilitatorClient,
  type SettleInput,
  type SettleResult,
  STELLAR_EXACT_SCHEME,
  stellarCaip2,
  toPaymentRequirements,
  type VerifyInput,
  type VerifyResult,
  type X402Terms,
} from "./facilitator.js";
export {
  createFacilitatorValidator,
  describeMismatches,
  type FacilitatorCapabilities,
  FacilitatorCheckError,
  type FacilitatorCheckReport,
  type FacilitatorKind,
  type FacilitatorValidator,
  type FacilitatorValidatorOptions,
  findMatchingKind,
  type PaywallMismatch,
  type PaywallTarget,
  type PaywallValidation,
  parseFacilitatorCapabilities,
  paymentTargets,
  type ValidationMode,
  validatePaywall,
} from "./facilitator-capabilities.js";
export {
  createFailoverFacilitator,
  createMemoryPinStore,
  type FailoverEvent,
  type FailoverFacilitatorOptions,
  type FailoverMember,
  type SettlementPinStore,
} from "./failover-facilitator.js";
export {
  type AbandonReason,
  type AuthorizedPayment,
  type AuthorizeOutcome,
  type BodyBinding,
  createPaidCall,
  type DynamicPriceFunction,
  type Gate,
  type GateOutcome,
  type PaidCall,
  type PaidCallConfig,
  type PaidCallDeps,
  type PaidCallSettleInput,
  type PaymentObserver,
  type PaymentObserverEvent,
  type PaymentObserverMetric,
  type PaymentOption,
  type PaymentOptionsConfig,
  type PaymentPrevalidationOptions,
  type PaywallConfig,
  type PaywallDeps,
  type PaywallGate,
  type PrevalidationRejection,
  type SettleOutcome,
  type SinglePaymentOptionConfig,
  type TollwayRequest,
  type TwoPhaseConfig,
} from "./gate.js";
export {
  GATE_ERROR_CODES,
  GATE_ERRORS,
  type GateErrorBody,
  type GateErrorCode,
  type GateErrorSpec,
  type GateRejection,
  type RenderedGateRejection,
  renderGateRejection,
} from "./gate-errors.js";
export {
  decodeHeader,
  decodePaymentRequiredHeader,
  decodePaymentResponseHeader,
  decodePaymentSignatureHeader,
  encodeHeader,
  encodePaymentRequiredHeader,
  encodePaymentResponseHeader,
  encodePaymentSignatureHeader,
  MPP_AUTHORIZATION_HEADER,
  PAYMENT_REQUIRED_HEADER,
  PAYMENT_RESPONSE_HEADER,
  PAYMENT_SIGNATURE_HEADER,
  readHeader,
  readMppCredential,
  TOLLWAY_CHANNEL_HEADER,
  TOLLWAY_QUOTE_HEADER,
  TOLLWAY_RECEIPT_HEADER,
} from "./headers.js";
export {
  type KeySetResponse,
  type KeySetResponseOptions,
  renderKeySetResponse,
} from "./key-set-response.js";
export {
  createMockMppChannelHandler,
  createMppChannelHandler,
  type MockMppChannelHandler,
  type MppChannelChallengeInput,
  type MppChannelChallengeResult,
  type MppChannelHandler,
  type MppChannelOptions,
  type MppChannelReconcileOutcome,
  type MppChannelRefusal,
  type MppChannelSettleInput,
  type MppChannelSettleResult,
  type MppChannelVerifyInput,
  type MppChannelVerifyResult,
  parseMppChannelCredential,
} from "./mpp-channel.js";
export {
  createMockMppChargeHandler,
  createMppChargeHandler,
  deriveMppChargeNonce,
  type MppChargeChallenge,
  type MppChargeChallengeInput,
  type MppChargeHandler,
  type MppChargeOptions,
  type MppChargeSettleInput,
  type MppChargeSettleResult,
  type MppChargeVerifyInput,
  type MppChargeVerifyResult,
} from "./mpp-charge.js";
export {
  createOfferReceiptJwsSigner,
  didKeyFromEd25519PublicKey,
  type OfferReceiptOptions,
} from "./offer-receipt.js";
export {
  createInMemoryPaymentReceiptArchive,
  createRedisPaymentReceiptArchive,
  type InMemoryPaymentReceiptArchiveOptions,
  type PaymentReceiptArchive,
  type RedisArchiveClient,
  type RedisPaymentReceiptArchiveOptions,
} from "./payment-receipt-archive.js";
export { createPaywall } from "./paywall.js";
export {
  BodyTooLargeError,
  bytesBody,
  concatChunks,
  type RequestBodySource,
  readBodyStream,
} from "./request-body.js";
export {
  createRouteTable,
  type RouteTable,
  type RouteTableEntry,
  type RouteTableMatch,
  type RouteTableOption,
} from "./route-table.js";
export {
  createInMemoryServicePolicyStore,
  type InMemoryServicePolicyStoreOptions,
  SERVICE_POLICY_DENIALS,
  type ServicePolicy,
  type ServicePolicyDecision,
  type ServicePolicyDenialCode,
  type ServicePolicyInput,
  type ServicePolicyReservation,
  type ServicePolicyStore,
  validateServicePolicy,
} from "./service-policy.js";
export {
  createInMemorySettlementLog,
  createRedisSettlementLog,
  type DuplicateSettlementReport,
  type RedisSettlementLogClient,
  type RedisSettlementLogOptions,
  type SettlementLog,
  type SettlementLogEntry,
} from "./settlement-log.js";
export {
  createHorizonSponsorBalanceReader,
  createSponsorMonitor,
  type SponsorBalanceReader,
  type SponsorHorizonClient,
  type SponsorMonitor,
  type SponsorMonitorOptions,
  type SponsorMonitorSink,
} from "./sponsor-monitor.js";
export {
  checkStellarExactPayment,
  createLatestLedgerSource,
  DEFAULT_MAX_PAYMENT_SIGNATURE_LENGTH,
  type LatestLedgerSource,
  type LatestLedgerSourceOptions,
  type PrevalidationReason,
  type PrevalidationResult,
  type StellarExactCheckOptions,
  type StellarExactTerms,
} from "./stellar-static-validation.js";
export {
  type HeldNodeResponse,
  type HoldableNodeResponse,
  type HoldResult,
  holdNodeResponse,
  type PaywallOptions,
  readBodyWithin,
  responseTooLarge,
  type SettlementTiming,
  settlementTiming,
  twoPhaseAuthorizer,
} from "./two-phase.js";
