package io.github.vegaforge.tollway.core

/**
 * The stable error codes shared by every Tollway SDK. [wire] is the string in
 * `spec/errors.json`; branch on the code, never on the message.
 */
public enum class TollwayErrorCode(
    public val wire: String,
) {
    NOT_IMPLEMENTED("not-implemented"),
    NO_VIABLE_MODEL("no-viable-model"),
    INVALID_RECEIPT("invalid-receipt"),
    INVALID_SIGNING_KEY("invalid-signing-key"),
    SIGNER_FAILED("signer-failed"),
    BODY_TOO_LARGE("body-too-large"),
    INVALID_AMOUNT("invalid-amount"),
    INVALID_QUOTE("invalid-quote"),
    INVALID_DISCOVERY("invalid-discovery"),
    INVALID_POLICY("invalid-policy"),
    CANONICALIZATION_FAILED("canonicalization-failed"),
    INVALID_SIGNATURE_ENCODING("invalid-signature-encoding"),
    INVALID_KEY_SET("invalid-key-set"),
    KEY_SET_UNAVAILABLE("key-set-unavailable"),
    BUDGET_EXCEEDED("budget-exceeded"),
    PAYMENT_FAILED("payment-failed"),
    OUTCOME_UNKNOWN("outcome-unknown"),
    FACILITATOR_UNSUPPORTED("facilitator-unsupported"),
    FACILITATOR_UNAVAILABLE("facilitator-unavailable"),
    FACILITATOR_INVALID_RESPONSE("facilitator-invalid-response"),
    POLICY_BLOCKED("policy-blocked"),
    OFFER_REJECTED("offer-rejected"),
    RECEIPT_VERIFICATION_FAILED("receipt-verification-failed"),
    RECEIPT_OFFER_MISMATCH("receipt-offer-mismatch"),
    OFFER_NETWORK_MISMATCH("offer-network-mismatch"),
    CHANNEL_NOT_FOUND("channel-not-found"),
    CHANNEL_NOT_OPEN("channel-not-open"),
    CHANNEL_ALREADY_CLOSED("channel-already-closed"),
    COMMITMENT_CONFLICT("commitment-conflict"),
    POLICY_RESERVATION("policy-reservation"),
    CHANNEL_POOL_EXHAUSTED("channel-pool-exhausted"),
    INVALID_STORE_CONFIG("invalid-store-config"),
    CORRUPT_CHANNEL_RECORD("corrupt-channel-record"),
    COMMITMENT_EXCEEDS_DEPOSIT("commitment-exceeds-deposit"),
    SETTLEMENT_MISMATCH("settlement-mismatch"),
    RECOVERY_NOT_EFFECTIVE("recovery-not-effective"),
    COUNTERPARTY_QUARANTINED("counterparty-quarantined"),
    CHANNEL_OPEN_FAILED("channel-open-failed"),
    INVALID_METRICS_QUERY("invalid-metrics-query"),
    INVALID_METRIC("invalid-metric"),
    METRICS_QUERY_TOO_LARGE("metrics-query-too-large"),
    INVALID_RECEIPT_QUERY("invalid-receipt-query"),
    INVALID_CURSOR("invalid-cursor"),
    CORRUPT_RECEIPT("corrupt-receipt"),
    RECEIPT_CONFLICT("receipt-conflict"),
    APPROVAL_TIMEOUT("approval-timeout"),
    APPROVAL_DENIED("approval-denied"),
    RECEIPT_LOG_CONFLICT("receipt-log-conflict"),
    CORRUPT_RECEIPT_LOG("corrupt-receipt-log"),
    ;

    override fun toString(): String = wire

    public companion object {
        /** The code with this wire string, or `null` when there is none. */
        @JvmStatic
        public fun fromWire(wire: String): TollwayErrorCode? = entries.firstOrNull { it.wire == wire }
    }
}

/**
 * An error Tollway throws on purpose. It is unchecked so Kotlin and Java
 * callers handle it alike; branch on [code], which is stable across releases.
 */
public open class TollwayException
    @JvmOverloads
    constructor(
        public val code: TollwayErrorCode,
        message: String,
        cause: Throwable? = null,
    ) : RuntimeException(message, cause)
