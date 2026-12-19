/**
 * Typed errors. Anything Tollway throws on purpose is a TollwayError with a
 * stable code, so callers can branch on `code` instead of parsing messages.
 */

export type TollwayErrorCode =
  | "not-implemented"
  | "no-viable-model"
  | "invalid-receipt"
  | "invalid-signing-key"
  | "signer-failed"
  | "body-too-large"
  | "invalid-amount"
  | "invalid-quote"
  | "invalid-discovery"
  | "invalid-policy"
  | "canonicalization-failed"
  | "invalid-signature-encoding"
  | "invalid-key-set"
  | "key-set-unavailable"
  | "budget-exceeded"
  | "payment-failed"
  | "outcome-unknown"
  | "facilitator-unsupported"
  | "facilitator-unavailable"
  | "facilitator-invalid-response"
  | "policy-blocked"
  | "offer-rejected"
  | "receipt-verification-failed"
  | "receipt-offer-mismatch"
  | "offer-network-mismatch"
  | "channel-not-found"
  | "channel-not-open"
  | "channel-already-closed"
  | "commitment-conflict"
  | "policy-reservation"
  | "channel-pool-exhausted"
  | "invalid-store-config"
  | "corrupt-channel-record"
  | "commitment-exceeds-deposit"
  | "settlement-mismatch"
  | "recovery-not-effective"
  | "counterparty-quarantined"
  | "channel-open-failed"
  | "invalid-metrics-query"
  | "invalid-metric"
  | "metrics-query-too-large"
  | "invalid-receipt-query"
  | "invalid-cursor"
  | "corrupt-receipt"
  | "receipt-conflict"
  | "approval-timeout"
  | "approval-denied"
  | "receipt-log-conflict"
  | "corrupt-receipt-log";

export type TollwayErrorOrigin = "core" | "server" | "client" | "channels";

export const TOLLWAY_ERROR_DETAILS: Readonly<
  Record<TollwayErrorCode, { origin: TollwayErrorOrigin; retryable: boolean; description: string }>
> = {
  "not-implemented": {
    origin: "core",
    retryable: false,
    description: "The requested feature is planned but not implemented.",
  },
  "no-viable-model": {
    origin: "core",
    retryable: false,
    description: "No settlement model could serve the request.",
  },
  "invalid-receipt": {
    origin: "core",
    retryable: false,
    description: "The receipt failed schema or signature validation.",
  },
  "invalid-signing-key": {
    origin: "core",
    retryable: false,
    description: "The configured signing key cannot sign or verify.",
  },
  "signer-failed": {
    origin: "core",
    retryable: false,
    description: "A signer could not produce a signature.",
  },
  "body-too-large": {
    origin: "server",
    retryable: false,
    description: "The request body exceeds the configured byte limit.",
  },
  "invalid-amount": {
    origin: "core",
    retryable: false,
    description: "An amount is not a non-negative integer string.",
  },
  "invalid-quote": {
    origin: "core",
    retryable: false,
    description: "A quote is malformed or inconsistent.",
  },
  "invalid-discovery": {
    origin: "core",
    retryable: false,
    description: "A discovery document is malformed or inconsistent.",
  },
  "invalid-policy": {
    origin: "core",
    retryable: false,
    description: "A policy document failed validation.",
  },
  "canonicalization-failed": {
    origin: "core",
    retryable: false,
    description: "Canonical JSON could not be produced for the value.",
  },
  "invalid-signature-encoding": {
    origin: "core",
    retryable: false,
    description: "A signature is not valid base64url.",
  },
  "invalid-key-set": {
    origin: "core",
    retryable: false,
    description: "A published key set failed validation.",
  },
  "key-set-unavailable": {
    origin: "core",
    retryable: true,
    description: "The trusted key set could not be fetched or parsed.",
  },
  "budget-exceeded": {
    origin: "core",
    retryable: false,
    description: "The configured spend budget would be exceeded.",
  },
  "payment-failed": {
    origin: "client",
    retryable: false,
    description: "A payment attempt failed before a receipt was obtained.",
  },
  "outcome-unknown": {
    origin: "core",
    retryable: false,
    description: "A settlement may have landed and its outcome is not known.",
  },
  "facilitator-unsupported": {
    origin: "core",
    retryable: false,
    description: "The facilitator does not support the requested scheme or network.",
  },
  "facilitator-unavailable": {
    origin: "server",
    retryable: true,
    description: "The facilitator could not be reached or did not answer in time.",
  },
  "facilitator-invalid-response": {
    origin: "server",
    retryable: false,
    description: "The facilitator answered with something the caller cannot trust.",
  },
  "policy-blocked": { origin: "core", retryable: false, description: "Policy refused the intent." },
  "offer-rejected": {
    origin: "core",
    retryable: false,
    description: "The service rejected the payment offer.",
  },
  "receipt-verification-failed": {
    origin: "client",
    retryable: false,
    description: "The received receipt failed verification.",
  },
  "receipt-offer-mismatch": {
    origin: "client",
    retryable: false,
    description: "The receipt does not match the offer it answers.",
  },
  "offer-network-mismatch": {
    origin: "client",
    retryable: false,
    description: "The offer network does not match the requested network.",
  },
  "channel-not-found": {
    origin: "channels",
    retryable: false,
    description: "The channel id is not tracked by this manager.",
  },
  "channel-not-open": {
    origin: "channels",
    retryable: false,
    description: "The channel is not in the open state.",
  },
  "channel-already-closed": {
    origin: "channels",
    retryable: false,
    description: "The channel cannot be closed from its current state.",
  },
  "commitment-conflict": {
    origin: "channels",
    retryable: false,
    description: "A compare-and-set lost to another channel writer.",
  },
  "policy-reservation": {
    origin: "channels",
    retryable: false,
    description: "A policy reservation could not be made or released.",
  },
  "channel-pool-exhausted": {
    origin: "channels",
    retryable: true,
    description: "No channel in the pool can serve the request.",
  },
  "invalid-store-config": {
    origin: "channels",
    retryable: false,
    description: "The channel store configuration is invalid.",
  },
  "corrupt-channel-record": {
    origin: "channels",
    retryable: false,
    description: "A stored channel record failed validation.",
  },
  "commitment-exceeds-deposit": {
    origin: "channels",
    retryable: false,
    description: "A commitment would exceed the channel deposit.",
  },
  "settlement-mismatch": {
    origin: "channels",
    retryable: false,
    description: "Settlement does not match the recorded commitment.",
  },
  "recovery-not-effective": {
    origin: "channels",
    retryable: true,
    description: "The ledger has not reached the recovery effective point.",
  },
  "counterparty-quarantined": {
    origin: "channels",
    retryable: false,
    description: "The counterparty is quarantined.",
  },
  "channel-open-failed": {
    origin: "channels",
    retryable: false,
    description: "Opening a payment channel failed before a voucher was signed.",
  },
  "invalid-metrics-query": {
    origin: "core",
    retryable: false,
    description: "A metrics query is malformed.",
  },
  "invalid-metric": { origin: "core", retryable: false, description: "A metric name is unknown." },
  "metrics-query-too-large": {
    origin: "core",
    retryable: false,
    description: "A metrics query exceeds its configured bound.",
  },
  "invalid-receipt-query": {
    origin: "client",
    retryable: false,
    description: "A receipt query is malformed.",
  },
  "invalid-cursor": {
    origin: "client",
    retryable: false,
    description: "A pagination cursor is invalid.",
  },
  "corrupt-receipt": {
    origin: "client",
    retryable: false,
    description: "A stored receipt failed validation.",
  },
  "receipt-conflict": {
    origin: "client",
    retryable: false,
    description: "A receipt for this id already exists with different contents.",
  },
  "approval-timeout": {
    origin: "client",
    retryable: false,
    description: "Waiting for payment approval timed out.",
  },
  "approval-denied": {
    origin: "client",
    retryable: false,
    description: "The user denied payment approval.",
  },
  "receipt-log-conflict": {
    origin: "core",
    retryable: false,
    description: "An entry does not extend the receipt log head.",
  },
  "corrupt-receipt-log": {
    origin: "core",
    retryable: false,
    description: "A receipt log entry or file failed validation.",
  },
};

/** Stable code order for generators; not part of the package's public entry point. */
export const TOLLWAY_ERROR_CODES = Object.keys(TOLLWAY_ERROR_DETAILS) as TollwayErrorCode[];

/** An error Tollway throws on purpose. Branch on `code`, which is stable across releases. */
export class TollwayError extends Error {
  readonly code: TollwayErrorCode;

  /**
   * `options.cause` keeps the underlying error, for example the network
   * error behind a failed facilitator call, so callers can classify it.
   */
  constructor(code: TollwayErrorCode, message: string, options?: { cause?: unknown }) {
    super(message, options);
    this.name = "TollwayError";
    this.code = code;
  }
}

/**
 * Thrown by stubs for work that is planned but not built. The reference
 * points at the docs/design.md section that describes the missing piece.
 */
export class NotImplementedError extends TollwayError {
  readonly reference: string;

  constructor(feature: string, reference: string) {
    super("not-implemented", `${feature} is not implemented yet. See ${reference}.`);
    this.name = "NotImplementedError";
    this.reference = reference;
  }
}

/**
 * How far a failed channel open got (#183). `not-submitted`: nothing reached
 * the chain. `failed`: a transaction was submitted and definitely failed.
 * `ambiguous`: a transaction may have landed, so a funded channel may exist
 * that nobody tracks.
 */
export type ChannelOpenSubmission = "not-submitted" | "failed" | "ambiguous";

/**
 * Thrown by a channel settler when opening a payment channel failed before
 * any voucher was signed or sent (#183, #184). It is the only error the
 * client treats as safe to fall back from: no payment has been offered to
 * the service, so paying the same request by x402 cannot pay it twice.
 */
export class ChannelOpenFailedError extends TollwayError {
  readonly counterparty: string;
  readonly asset: string;
  readonly submission: ChannelOpenSubmission;
  /** The channel contract id, when the open got far enough to have one. */
  readonly channelId?: string;
  /** The open transaction hash, when one was submitted. */
  readonly txHash?: string;

  constructor(details: {
    counterparty: string;
    asset: string;
    submission: ChannelOpenSubmission;
    channelId?: string;
    txHash?: string;
    cause?: unknown;
  }) {
    super(
      "channel-open-failed",
      `could not open a channel to ${details.counterparty} for ${details.asset} (${details.submission})`,
      details.cause === undefined ? undefined : { cause: details.cause },
    );
    this.name = "ChannelOpenFailedError";
    this.counterparty = details.counterparty;
    this.asset = details.asset;
    this.submission = details.submission;
    if (details.channelId !== undefined) this.channelId = details.channelId;
    if (details.txHash !== undefined) this.txHash = details.txHash;
  }
}
