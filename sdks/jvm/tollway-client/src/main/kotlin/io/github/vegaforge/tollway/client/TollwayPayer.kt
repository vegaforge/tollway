package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.policy.PaymentIntent
import io.github.vegaforge.tollway.core.policy.PolicyEngine
import io.github.vegaforge.tollway.core.policy.PolicyReservation
import io.github.vegaforge.tollway.core.policy.PolicyTrace
import io.github.vegaforge.tollway.core.receipt.ReceiptVerifier
import io.github.vegaforge.tollway.core.receipt.Receipts
import io.github.vegaforge.tollway.core.receipt.SignedReceipt
import io.github.vegaforge.tollway.core.router.DefaultModelRouter
import io.github.vegaforge.tollway.core.router.ModelRouter
import io.github.vegaforge.tollway.core.router.RouteInput
import okhttp3.OkHttpClient
import java.time.Clock

/** A paid response with the verified receipt that is bound to the offer it paid. */
public class PaidResult<R> internal constructor(
    public val response: PaidHttpResponse<R>,
    public val receipt: SignedReceipt,
    public val offer: PaymentOffer,
    public val model: SettlementModel,
    /** The policy trace that admitted the payment; `null` without a policy engine. */
    public val trace: PolicyTrace?,
)

/** Thrown with code `policy-blocked` when the policy refuses a payment before anything is signed. */
public class PolicyBlockedException(
    public val rule: String,
    public val detail: String,
    public val trace: PolicyTrace,
) : TollwayException(TollwayErrorCode.POLICY_BLOCKED, "policy blocked payment: $rule ($detail)")

/** Thrown with code `receipt-verification-failed` when the receipt's signature does not verify. */
public class ReceiptVerificationException(
    public val reason: String,
) : TollwayException(TollwayErrorCode.RECEIPT_VERIFICATION_FAILED, "receipt failed verification: $reason")

/**
 * The payment settled but its receipt failed verification or binding, so the
 * policy hold was neither committed nor released. [cause] is the
 * [ReceiptVerificationException] or [ReceiptOfferMismatchException]; the code
 * is the cause's. The caller decides: commit [reservation] when the money
 * moved, release it after reconciling that it did not. Left alone, the hold
 * expires with the engine's reservation TTL.
 */
public class UnconfirmedSettlementException(
    public val reservation: PolicyReservation?,
    cause: TollwayException,
) : TollwayException(cause.code, "the payment settled but its receipt was refused: ${cause.message}", cause)

/** Waits out a `Retry-After`. Tests inject one that returns at once. */
public fun interface Sleeper {
    public fun sleep(millis: Long)
}

/**
 * The paying client, after packages/client/src/index.ts: reads a 402 into an
 * offer, runs the offer checks, routes, holds the spend on the policy engine,
 * pays over x402 on Stellar with retries, verifies the receipt and binds it
 * to the offer, and only then commits the hold. A settlement that fails
 * releases the hold.
 *
 * Blocking and thread-safe: the policy engine serialises its own state, and
 * every call keeps its own attempt state. Build one with [builder].
 */
public class TollwayPayer private constructor(
    builder: Builder,
) {
    private val network: StellarNetwork = builder.network ?: throw IllegalArgumentException("network is required")
    private val signer: X402Signer = builder.signer ?: throw IllegalArgumentException("signer is required")
    private val policy: PolicyEngine? = builder.policy
    private val router: ModelRouter = builder.router
    private val verifier: ReceiptVerifier? = builder.verifier
    private val offerChecks: OfferChecks = builder.offerChecks
    private val maxAttempts: Int = builder.maxAttempts.coerceIn(1, MAX_ATTEMPTS_CEILING)
    private val sleeper: Sleeper = builder.sleeper
    private val clock: Clock = builder.clock
    private val receiptMaxSkewMs: Long = builder.receiptMaxSkewMs
    private val settler =
        X402Settler(ExactStellarScheme(signer, network, builder.endpoints, builder.httpClient, clock), network, offerChecks)

    /** The network this payer pays on. */
    public fun network(): StellarNetwork = network

    /**
     * Pays the 402 [challenge] that a request for [resource] with [body]
     * got. [sender] resends that request with the payment header. Throws a
     * [TollwayException] subtype for every refusal; nothing is signed before
     * the offer checks, the router and the policy have passed it.
     */
    @JvmOverloads
    public fun <R> pay(
        resource: String,
        challenge: PaidHttpResponse<R>,
        sender: PaidRequestSender<R>,
        body: ByteArray = ByteArray(0),
    ): PaidResult<R> {
        // Only the headers are needed from here on; the 402 is freed before the paid request goes out.
        challenge.close()
        val offer = Challenges.bindToBody(Challenges.offer(challenge.headers, resource, network), challenge.headers, body)
        OfferChecks.run(offer, offer.resource, network, offerChecks)
        val route = router.decide(RouteInput(offer.payTo, offer.resource, offer, allowedModels = listOf(SettlementModel.X402)))
        if (route.model != SettlementModel.X402) {
            throw TollwayException(
                TollwayErrorCode.NO_VIABLE_MODEL,
                "the router chose ${route.model.wire} for ${offer.resource}, but this client settles x402 only",
            )
        }
        val attempt = Attempt(offer, challenge, sender)
        val exchange = attempt.settle()
        return attempt.confirm(exchange)
    }

    /** One payment's state: the hold in flight, the pinned terms and the current challenge. */
    private inner class Attempt<R>(
        private val offer: PaymentOffer,
        private var challenge: PaidHttpResponse<R>,
        private val sender: PaidRequestSender<R>,
    ) {
        private val intent = PaymentIntent(offer.payTo, offer.resource, offer.amountValue, offer.asset, SettlementModel.X402)
        private var held: PolicyReservation? = null
        private var trace: PolicyTrace? = null

        fun settle(): PaidExchange<R> {
            admit()
            @Suppress("TooGenericExceptionCaught") // Any failure, a signer's or the SDK's included, must give the hold back.
            try {
                return settleWithRetry()
            } catch (failure: RuntimeException) {
                // Only a settled payment counts against a budget, as in the TypeScript client.
                release()
                throw failure
            }
        }

        private fun admit() {
            val engine = policy ?: return
            val attempt = engine.reserve(intent)
            trace = attempt.trace
            held = attempt.reservation
            if (!attempt.trace.allowed) {
                val failing = attempt.trace.firstFailure()
                throw PolicyBlockedException(failing?.rule ?: "policy", failing?.detail ?: "the policy refused the payment", attempt.trace)
            }
        }

        private fun release() {
            val reservation = held ?: return
            held = null
            policy?.release(reservation)
        }

        private fun settleWithRetry(): PaidExchange<R> {
            var next: () -> PaidExchange<R> = { settler.pay(offer, pinned, challenge, sender) }
            var attempt = 1
            while (true) {
                try {
                    return next()
                } catch (outcome: SettlementOutcomeException) {
                    next = afterFailure(outcome, attempt)
                }
                attempt += 1
            }
        }

        private var pinned: SignedTerms? = null

        /** What to try after [outcome] on settler call [attempt], or the error that ends the payment. */
        @Suppress("UNCHECKED_CAST") // A settler resends and re-challenges with the caller's own response type R.
        private fun afterFailure(
            outcome: SettlementOutcomeException,
            attempt: Int,
        ): () -> PaidExchange<R> =
            when (outcome.kind) {
                SettlementOutcomeKind.AMBIGUOUS -> {
                    throw AmbiguousSettlementException(outcome.reason, outcome)
                }

                SettlementOutcomeKind.FATAL -> {
                    throw outcome
                }

                SettlementOutcomeKind.SETTLEMENT_IN_PROGRESS -> {
                    waitFor(outcome, attempt) as () -> PaidExchange<R>
                }

                SettlementOutcomeKind.RETRYABLE_WITH_FRESH_AUTH -> {
                    val fresh = outcome.challenge as PaidHttpResponse<R>
                    fresh.close()
                    if (attempt >= maxAttempts) throw outcome
                    pinned = outcome.signedTerms ?: pinned
                    challenge = fresh
                    // A new authorization is a new attempt: the last hold goes back and the policy is asked again.
                    release()
                    admit()
                    val terms = pinned
                    ({ settler.pay(offer, terms, challenge, sender) })
                }
            }

        /** Waits out `Retry-After` and returns the resend, or ends the payment as an unknown outcome. */
        private fun waitFor(
            outcome: SettlementOutcomeException,
            attempt: Int,
        ): () -> PaidExchange<*> {
            val resend = outcome.resend
            val waitMs = outcome.retryAfterMs
            val withinBounds = waitMs != null && waitMs <= MAX_RETRY_AFTER_MS && attempt < maxAttempts
            if (resend == null || waitMs == null || !withinBounds) {
                throw AmbiguousSettlementException("${outcome.reason}, and the client stopped waiting for it", outcome)
            }
            try {
                sleeper.sleep(waitMs)
            } catch (interrupted: InterruptedException) {
                Thread.currentThread().interrupt()
                throw AmbiguousSettlementException("${outcome.reason}, and the wait for it was interrupted", interrupted)
            }
            return resend
        }

        /** Verifies and binds the receipt, then commits the hold. */
        fun confirm(exchange: PaidExchange<R>): PaidResult<R> {
            val receipt =
                try {
                    val verified = verified(exchange.receipt)
                    ReceiptBinding.assertReceiptMatchesOffer(
                        verified,
                        offer,
                        SettlementModel.X402,
                        network,
                        signer.address,
                        clock.instant(),
                        receiptMaxSkewMs,
                    )
                    verified
                } catch (refused: TollwayException) {
                    exchange.response.close()
                    throw UnconfirmedSettlementException(held, refused)
                }
            held?.let { policy?.commit(it) }
            held = null
            return PaidResult(exchange.response, receipt, offer, SettlementModel.X402, trace)
        }

        private fun verified(receipt: SignedReceipt): SignedReceipt {
            val trusted = verifier ?: return receipt
            val verification = Receipts.verify(receipt.toJson(), trusted, clock.instant())
            if (!verification.valid) throw ReceiptVerificationException(verification.reason ?: "the receipt did not verify")
            return verification.receipt ?: throw ReceiptVerificationException("the verifier returned no receipt")
        }
    }

    /** Settings for a [TollwayPayer]. [network] and [signer] are required. */
    public class Builder internal constructor() {
        internal var network: StellarNetwork? = null
        internal var signer: X402Signer? = null
        internal var policy: PolicyEngine? = null
        internal var router: ModelRouter = DefaultModelRouter()
        internal var verifier: ReceiptVerifier? = null
        internal var offerChecks: OfferChecks = OfferChecks.NONE
        internal var maxAttempts: Int = DEFAULT_MAX_ATTEMPTS
        internal var sleeper: Sleeper = Sleeper { Thread.sleep(it) }
        internal var clock: Clock = Clock.systemUTC()
        internal var endpoints: StellarEndpoints = StellarEndpoints()
        internal var httpClient: OkHttpClient = OkHttpClient()
        internal var receiptMaxSkewMs: Long = ReceiptBinding.DEFAULT_MAX_SKEW_MS

        public fun network(value: StellarNetwork): Builder = apply { network = value }

        public fun signer(value: X402Signer): Builder = apply { signer = value }

        /** The spend authority. Without one, every offer that passes the checks is paid. */
        public fun policy(value: PolicyEngine?): Builder = apply { policy = value }

        public fun router(value: ModelRouter): Builder = apply { router = value }

        /** Verifies receipt signatures. Without one, receipts are bound to the offer but unauthenticated. */
        public fun verifier(value: ReceiptVerifier?): Builder = apply { verifier = value }

        public fun offerChecks(value: OfferChecks): Builder = apply { offerChecks = value }

        /** Settler calls per payment, counting resends. Defaults to 2; clamped to 1..5. */
        public fun maxAttempts(value: Int): Builder = apply { maxAttempts = value }

        public fun sleeper(value: Sleeper): Builder = apply { sleeper = value }

        public fun clock(value: Clock): Builder = apply { clock = value }

        /** Soroban RPC and Horizon URLs. Mainnet needs an RPC URL. */
        public fun endpoints(value: StellarEndpoints): Builder = apply { endpoints = value }

        /** The client for Soroban RPC and Horizon calls. Never give it a Tollway interceptor. */
        public fun httpClient(value: OkHttpClient): Builder = apply { httpClient = value }

        public fun receiptMaxSkewMs(value: Long): Builder = apply { receiptMaxSkewMs = value }

        public fun build(): TollwayPayer = TollwayPayer(this)
    }

    public companion object {
        private const val DEFAULT_MAX_ATTEMPTS = 2
        private const val MAX_ATTEMPTS_CEILING = 5

        /** The longest `Retry-After` waited out; longer means the outcome is unknown to the caller. */
        public const val MAX_RETRY_AFTER_MS: Long = 30_000L

        @JvmStatic
        public fun builder(): Builder = Builder()
    }
}
