package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import java.io.IOException

/**
 * One HTTP response as the payer sees it, whatever library produced it.
 * [close] frees a response the payer discards, such as a 402 it answers.
 */
public class PaidHttpResponse<R>
    @JvmOverloads
    constructor(
        public val status: Int,
        public val headers: HttpHeaders,
        public val response: R,
        private val closer: AutoCloseable? = null,
    ) : AutoCloseable {
        override fun close() {
            closer?.close()
        }
    }

/** Sends the caller's original request again with [extraHeaders] added: the paid retry. */
public fun interface PaidRequestSender<R> {
    @Throws(IOException::class)
    public fun send(extraHeaders: Map<String, String>): PaidHttpResponse<R>
}

/** How a settlement attempt ended, after packages/client/src/retry.ts. */
public enum class SettlementOutcomeKind(
    public val wire: String,
) {
    /** Refused before settling (an expired authorization, a used nonce): signing again is safe. */
    RETRYABLE_WITH_FRESH_AUTH("retryable-with-fresh-auth"),

    /** The same payment is settling now: wait `Retry-After` and resend the identical header. */
    SETTLEMENT_IN_PROGRESS("settlement-in-progress"),

    /** The payment may have landed. Never retried with a new authorization. */
    AMBIGUOUS("ambiguous"),

    /** Refused for a reason another attempt will not fix. */
    FATAL("fatal"),
    ;

    override fun toString(): String = wire
}

/** The terms a settler signed: what the next challenge must still ask for before signing again. */
public data class SignedTerms(
    val amount: String,
    val asset: String,
    val payTo: String,
)

/**
 * A classified settlement failure. `ambiguous` carries `outcome-unknown`;
 * every other kind `payment-failed`.
 */
public class SettlementOutcomeException internal constructor(
    public val kind: SettlementOutcomeKind,
    public val reason: String,
    cause: Throwable? = null,
    /** For [SettlementOutcomeKind.RETRYABLE_WITH_FRESH_AUTH]: what was signed. */
    public val signedTerms: SignedTerms? = null,
    /** For [SettlementOutcomeKind.SETTLEMENT_IN_PROGRESS]: the service's `Retry-After`. */
    public val retryAfterMs: Long? = null,
    internal val challenge: PaidHttpResponse<*>? = null,
    internal val resend: (() -> PaidExchange<*>)? = null,
) : TollwayException(
        if (kind == SettlementOutcomeKind.AMBIGUOUS) TollwayErrorCode.OUTCOME_UNKNOWN else TollwayErrorCode.PAYMENT_FAILED,
        "settlement ${kind.wire}: $reason",
        cause,
    )

/**
 * Thrown when the payment may have landed and only the outcome is unknown.
 * Do not pay again with a fresh authorization: reconcile first. Code
 * `outcome-unknown`.
 */
public class AmbiguousSettlementException(
    public val reason: String,
    cause: Throwable? = null,
) : TollwayException(TollwayErrorCode.OUTCOME_UNKNOWN, "settlement outcome unknown: $reason", cause)

/** A paid response and the receipt header it carried, before verification. */
public class PaidExchange<R> internal constructor(
    public val response: PaidHttpResponse<R>,
    internal val receipt: io.github.vegaforge.tollway.core.receipt.SignedReceipt,
)
