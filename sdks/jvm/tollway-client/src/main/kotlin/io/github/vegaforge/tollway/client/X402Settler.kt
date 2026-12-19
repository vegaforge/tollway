package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Headers
import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.TollwayException
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import org.stellar.sdk.exception.NetworkException
import java.io.IOException

/**
 * Pays an x402 V2 challenge on Stellar, after
 * packages/client/src/x402-settler.ts: picks the `exact` option for the
 * network inside the allowlists, refuses one that does not match the
 * approved offer (or, on a retry, the terms already signed), signs it, sends
 * it once and classifies the answer.
 */
internal class X402Settler(
    private val scheme: ExactStellarScheme,
    private val network: io.github.vegaforge.tollway.core.StellarNetwork,
    private val offerChecks: OfferChecks,
) {
    fun <R> pay(
        offer: PaymentOffer,
        pinned: SignedTerms?,
        challenge: PaidHttpResponse<R>,
        sender: PaidRequestSender<R>,
    ): PaidExchange<R> {
        val resource = offer.resource
        if (challenge.status != PAYMENT_REQUIRED) {
            Challenges.fail("expected a 402 challenge from $resource, got ${challenge.status}")
        }
        val value =
            Challenges.header(challenge.headers, Challenges.PAYMENT_REQUIRED_HEADER)?.takeIf { it.isNotEmpty() }
                ?: Challenges.fail("the 402 from $resource has no ${Challenges.PAYMENT_REQUIRED_HEADER} header")
        val paymentRequired = Challenges.paymentRequired(value, resource)
        val accepts =
            paymentRequired["accepts"] as? JsonArray
                ?: Challenges.fail("the ${Challenges.PAYMENT_REQUIRED_HEADER} header from $resource lists no payment options")
        val requirements =
            accepts.filterIsInstance<JsonObject>().firstOrNull { option ->
                option.text("scheme") == "exact" &&
                    option.text("network") == network.caip2 &&
                    offerChecks.passesAllowlists(option.text("payTo").orEmpty(), option.text("asset").orEmpty())
            } ?: Challenges.fail(
                "the 402 from $resource has no Stellar exact option for ${network.caip2}" +
                    if (offerChecks == OfferChecks.NONE) "" else " within the offer-check allowlists",
            )
        val terms =
            SignedTerms(requirements.text("amount").orEmpty(), requirements.text("asset").orEmpty(), requirements.text("payTo").orEmpty())
        assertMatchesOffer(terms, offer)
        pinned?.let { assertMatchesPinned(terms, it, resource) }

        val payload =
            try {
                scheme.paymentPayload(paymentRequired, requirements)
            } catch (error: TollwayException) {
                Challenges.fail("could not sign the x402 payment for $resource: ${error.message}")
            } catch (error: NetworkException) {
                Challenges.fail("could not sign the x402 payment for $resource: the Stellar RPC failed (${error.message})")
            }
        val header = Headers.encodeX402(payload)
        return submit(resource, terms, header, sender)
    }

    /**
     * Sends the signed payment and classifies the answer. A 409 marked in
     * progress resends this exact header: the same payment, never a new one.
     */
    private fun <R> submit(
        resource: String,
        terms: SignedTerms,
        header: String,
        sender: PaidRequestSender<R>,
    ): PaidExchange<R> {
        val paid =
            try {
                sender.send(mapOf(Challenges.PAYMENT_SIGNATURE_HEADER to header))
            } catch (error: IOException) {
                // The signed request may have reached the service and settled, with only the answer lost.
                throw SettlementOutcomeException(
                    SettlementOutcomeKind.AMBIGUOUS,
                    "the paid request to $resource failed after it was sent: ${error.message}",
                    error,
                )
            }
        val status = paid.status
        when {
            status == PAYMENT_REQUIRED -> {
                // Challenged again instead of settled: nothing moved, so signing afresh is safe.
                throw SettlementOutcomeException(
                    SettlementOutcomeKind.RETRYABLE_WITH_FRESH_AUTH,
                    "$resource answered the signed payment with another 402",
                    signedTerms = terms,
                    challenge = paid,
                )
            }

            status == CONFLICT -> {
                conflict(resource, terms, header, sender, paid)
            }

            status >= SERVER_ERROR -> {
                paid.close()
                // A settle failure is 502 today; the transaction may have landed and only the answer failed.
                throw SettlementOutcomeException(SettlementOutcomeKind.AMBIGUOUS, "$resource answered the signed payment with $status")
            }

            status !in OK_RANGE -> {
                paid.close()
                throw SettlementOutcomeException(SettlementOutcomeKind.FATAL, "$resource answered the signed payment with $status")
            }
        }
        val receipt =
            try {
                ReceiptHeader.read(paid.headers, resource)
            } catch (error: TollwayException) {
                paid.close()
                throw error
            }
        return PaidExchange(paid, receipt)
    }

    private fun <R> conflict(
        resource: String,
        terms: SignedTerms,
        header: String,
        sender: PaidRequestSender<R>,
        paid: PaidHttpResponse<R>,
    ): Nothing {
        paid.close()
        val retryAfterMs = retryAfterMs(Challenges.header(paid.headers, "Retry-After"))
        // Without Retry-After the payment already settled for a different offer, or the 409 is unreadable.
        if (retryAfterMs == null) {
            throw SettlementOutcomeException(
                SettlementOutcomeKind.AMBIGUOUS,
                "$resource answered the signed payment with 409 and no Retry-After; the payment may already have settled",
            )
        }
        throw SettlementOutcomeException(
            SettlementOutcomeKind.SETTLEMENT_IN_PROGRESS,
            "$resource is already settling this payment",
            retryAfterMs = retryAfterMs,
            resend = { submit(resource, terms, header, sender) },
        )
    }

    /** The client approved the offer, not whatever the 402 asks for. */
    private fun assertMatchesOffer(
        terms: SignedTerms,
        offer: PaymentOffer,
    ) {
        val resource = offer.resource
        when {
            terms.amount != offer.amount -> {
                Challenges.fail("the 402 from $resource asks for ${terms.amount}, but the offer was ${offer.amount}")
            }

            terms.payTo != offer.payTo -> {
                Challenges.fail("the 402 from $resource pays ${terms.payTo}, not the offer's payee ${offer.payTo}")
            }

            CONTRACT_ADDRESS.matches(offer.asset) && terms.asset != offer.asset -> {
                Challenges.fail("the 402 from $resource charges asset ${terms.asset}, not ${offer.asset}")
            }
        }
    }

    /** A retry signs only what the first attempt signed. */
    private fun assertMatchesPinned(
        terms: SignedTerms,
        pinned: SignedTerms,
        resource: String,
    ) {
        val changed =
            listOfNotNull(
                "amount".takeIf { terms.amount != pinned.amount },
                "asset".takeIf { terms.asset != pinned.asset },
                "payTo".takeIf { terms.payTo != pinned.payTo },
            )
        if (changed.isNotEmpty()) {
            throw SettlementOutcomeException(
                SettlementOutcomeKind.FATAL,
                "the offer from $resource changed between attempts (${changed.joinToString(", ")}); not signing again",
            )
        }
    }

    internal companion object {
        const val PAYMENT_REQUIRED = 402
        const val CONFLICT = 409
        const val SERVER_ERROR = 500
        val OK_RANGE = 200..299
        private val CONTRACT_ADDRESS = Regex("C[A-Z2-7]{55}")
        private val RETRY_AFTER = Regex("[0-9]{1,6}")
        private const val MILLIS_PER_SECOND = 1000L

        /** `Retry-After` as whole seconds, the form the gate sends; anything else counts as absent. */
        fun retryAfterMs(header: String?): Long? {
            val value = header?.trim() ?: return null
            return if (RETRY_AFTER.matches(value)) value.toLong() * MILLIS_PER_SECOND else null
        }
    }
}
