package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Amounts
import io.github.vegaforge.tollway.core.Headers
import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.receipt.SignedReceipt
import java.math.BigInteger
import java.net.URI
import java.net.URISyntaxException
import java.time.Duration
import java.time.Instant

/** The check an offer failed. */
public enum class OfferCheckName(
    public val wire: String,
) {
    STRUCTURAL("structural"),
    NETWORK("network"),
    ALLOWED_ASSETS("allowedAssets"),
    MAX_AMOUNT("maxAmount"),
    ALLOWED_PAYEES("allowedPayees"),
    ;

    override fun toString(): String = wire
}

/** Thrown with code `offer-rejected` when an offer fails [checkName]. */
public class OfferRejectedException(
    public val checkName: OfferCheckName,
    detail: String,
) : TollwayException(TollwayErrorCode.OFFER_REJECTED, "offer rejected by check \"${checkName.wire}\": $detail")

/**
 * Per-offer validity checks, after packages/client/src/offer-checks.ts. A 402
 * is attacker-controlled input, so these run before routing, policy and any
 * signature. Every field is optional; `maxAmount` fails closed for an asset
 * it does not list.
 */
public data class OfferChecks
    @JvmOverloads
    constructor(
        /** Largest amount per asset, in the asset's smallest unit. */
        val maxAmount: Map<String, BigInteger>? = null,
        val allowedPayees: Set<String>? = null,
        val allowedAssets: Set<String>? = null,
        /** Accept a zero amount. Off by default: a free offer that asks for a signature is more likely a probe. */
        val allowZeroAmount: Boolean = false,
    ) {
        init {
            maxAmount?.forEach { (asset, ceiling) ->
                require(asset.isNotEmpty()) { "offerChecks.maxAmount has an empty asset key" }
                require(ceiling.signum() >= 0) { "offerChecks.maxAmount[\"$asset\"] must not be negative" }
            }
            require(allowedPayees?.none { it.isEmpty() } ?: true) { "offerChecks.allowedPayees must hold non-empty strings" }
            require(allowedAssets?.none { it.isEmpty() } ?: true) { "offerChecks.allowedAssets must hold non-empty strings" }
        }

        /** True when the payee and asset pass the allowlists. */
        public fun passesAllowlists(
            payTo: String,
            asset: String,
        ): Boolean = (allowedPayees?.contains(payTo) ?: true) && (allowedAssets?.contains(asset) ?: true)

        public companion object {
            /** No configured checks; the built-in structural and network checks still run. */
            @JvmField
            public val NONE: OfferChecks = OfferChecks()

            /**
             * Runs the built-in and configured checks, in order: structural,
             * network, allowedAssets, maxAmount, allowedPayees.
             */
            @JvmStatic
            public fun run(
                offer: PaymentOffer,
                requestResource: String,
                clientNetwork: StellarNetwork,
                checks: OfferChecks = NONE,
            ) {
                structural(offer, requestResource, checks.allowZeroAmount)
                if (offer.network != clientNetwork) {
                    throw OfferRejectedException(
                        OfferCheckName.NETWORK,
                        "offer is for network \"${offer.network.wire}\" but the client requires \"${clientNetwork.wire}\"",
                    )
                }
                if (checks.allowedAssets != null && offer.asset !in checks.allowedAssets) {
                    throw OfferRejectedException(
                        OfferCheckName.ALLOWED_ASSETS,
                        "asset \"${offer.asset}\" is not in the allowed-assets list",
                    )
                }
                checks.maxAmount?.let { maxAmount(offer, it) }
                if (checks.allowedPayees != null && offer.payTo !in checks.allowedPayees) {
                    throw OfferRejectedException(
                        OfferCheckName.ALLOWED_PAYEES,
                        "payee \"${offer.payTo}\" is not in the allowed-payees list",
                    )
                }
            }

            private fun structural(
                offer: PaymentOffer,
                requestResource: String,
                allowZero: Boolean,
            ) {
                val problem =
                    when {
                        offer.payTo.isBlank() -> {
                            "offer.payTo is empty"
                        }

                        offer.asset.isBlank() -> {
                            "offer.asset is empty"
                        }

                        offer.models.isEmpty() -> {
                            "offer.models is empty"
                        }

                        !Amounts.isAmount(offer.amount) -> {
                            "offer.amount \"${offer.amount}\" is not an integer string in base units"
                        }

                        !allowZero && offer.amountValue.signum() == 0 -> {
                            "offer.amount is zero; set offerChecks.allowZeroAmount to accept free offers"
                        }

                        ReceiptBinding.resourceIdentity(offer.resource) != ReceiptBinding.resourceIdentity(requestResource) -> {
                            "the offer is for \"${ReceiptBinding.resourceIdentity(offer.resource)}\" " +
                                "but the agent requested \"${ReceiptBinding.resourceIdentity(requestResource)}\""
                        }

                        else -> {
                            null
                        }
                    }
                problem?.let { throw OfferRejectedException(OfferCheckName.STRUCTURAL, it) }
            }

            private fun maxAmount(
                offer: PaymentOffer,
                ceilings: Map<String, BigInteger>,
            ) {
                val ceiling =
                    ceilings[offer.asset]
                        ?: throw OfferRejectedException(
                            OfferCheckName.MAX_AMOUNT,
                            "asset \"${offer.asset}\" has no maxAmount entry, and maxAmount fails closed",
                        )
                if (offer.amountValue > ceiling) {
                    throw OfferRejectedException(
                        OfferCheckName.MAX_AMOUNT,
                        "offer amount ${offer.amount} exceeds the maximum $ceiling for asset \"${offer.asset}\"",
                    )
                }
            }
        }
    }

/** Thrown with code `receipt-offer-mismatch`; [field] names the first field that differs. */
public class ReceiptOfferMismatchException(
    public val field: String,
    detail: String,
) : TollwayException(TollwayErrorCode.RECEIPT_OFFER_MISMATCH, "receipt does not match the paid offer: $field $detail")

/**
 * Checks that a receipt describes the payment the agent made, after
 * packages/client/src/receipt-binding.ts. A valid signature only proves the
 * service signed something; this proves it signed this payment.
 */
public object ReceiptBinding {
    /** Default allowed distance between `issuedAt` and the client clock: five minutes. */
    public const val DEFAULT_MAX_SKEW_MS: Long = 5 * 60_000L

    /** The path and query of an absolute URL; anything else is already a path and is returned as is. */
    @JvmStatic
    public fun resourceIdentity(resource: String): String {
        val uri =
            try {
                URI(resource)
            } catch (expected: URISyntaxException) {
                return resource
            }
        if (!uri.isAbsolute || uri.rawAuthority == null) return resource
        val path = uri.rawPath?.takeIf { it.isNotEmpty() } ?: "/"
        val query = uri.rawQuery?.takeIf { it.isNotEmpty() }?.let { "?$it" } ?: ""
        return path + query
    }

    /** Refuses an offer whose resource is not the URL the agent requested. */
    @JvmStatic
    public fun assertOfferForRequest(
        requested: String,
        offer: PaymentOffer,
    ) {
        if (resourceIdentity(requested) != resourceIdentity(offer.resource)) {
            throw ReceiptOfferMismatchException(
                "resource",
                "the offer is for \"${resourceIdentity(offer.resource)}\" but the agent requested \"${resourceIdentity(requested)}\"",
            )
        }
    }

    /**
     * Throws [ReceiptOfferMismatchException] naming the first receipt field
     * that does not describe the paid offer: amount, asset, payee, resource,
     * network, model, settlement kind, payer when the settler knows it, and
     * `issuedAt` within [maxSkewMs] of [now].
     */
    @JvmStatic
    @Suppress("LongParameterList") // One parameter per fact the receipt is checked against.
    public fun assertReceiptMatchesOffer(
        receipt: SignedReceipt,
        offer: PaymentOffer,
        model: SettlementModel,
        network: StellarNetwork,
        payer: String?,
        now: Instant,
        maxSkewMs: Long = DEFAULT_MAX_SKEW_MS,
    ) {
        val body = receipt.receipt
        // Amounts are integer strings, so string equality is exact: "010" and "10" differ.
        val fields =
            listOf(
                Triple("amount", offer.amount, body.amount),
                Triple("asset", offer.asset, body.asset),
                Triple("payee", offer.payTo, body.payee),
                Triple("resource", offer.resource, body.resource),
                Triple("network", network.wire, body.network.wire),
                Triple("model", model.wire, body.model.wire),
                Triple("settlement.kind", settlementKind(model), body.settlement.kind),
            )
        for ((field, expected, actual) in fields) {
            if (expected != actual) throw mismatch(field, expected, actual)
        }
        if (payer != null && body.payer != payer) throw mismatch("payer", payer, body.payer)
        val skew = Duration.between(body.issuedAtInstant, now).abs()
        if (skew.toMillis() > maxSkewMs) {
            throw ReceiptOfferMismatchException("issuedAt", "${body.issuedAt} is more than ${maxSkewMs}ms from the client clock")
        }
    }

    private fun settlementKind(model: SettlementModel): String =
        when (model) {
            SettlementModel.MPP_CHANNEL -> "channel-commitment"
            SettlementModel.X402, SettlementModel.MPP_CHARGE -> "transaction"
        }

    private fun mismatch(
        field: String,
        expected: String,
        actual: String,
    ) = ReceiptOfferMismatchException(field, "is \"$actual\", expected \"$expected\"")
}

/** Reads the signed receipt a gate returns with a paid response, after packages/client/src/receipt-header.ts. */
public object ReceiptHeader {
    /** The header the gate puts Tollway's signed receipt in, for every model. */
    public const val NAME: String = "TOLLWAY-RECEIPT"

    /**
     * The receipt in [NAME], parsed with the strict schema. Throws
     * `invalid-receipt` when it is missing, not base64 JSON, or not a
     * Tollway receipt. The signature is not checked here.
     */
    @JvmStatic
    public fun read(
        headers: HttpHeaders,
        resource: String,
    ): SignedReceipt {
        val value =
            Challenges.header(headers, NAME)?.takeIf { it.isNotEmpty() }
                ?: throw TollwayException(TollwayErrorCode.INVALID_RECEIPT, "$resource settled the payment but sent no $NAME header")
        val json =
            try {
                Headers.decodeTollway(value)
            } catch (error: TollwayException) {
                throw TollwayException(
                    TollwayErrorCode.INVALID_RECEIPT,
                    "the $NAME header from $resource is not base64 JSON: ${error.message}",
                    error,
                )
            }
        return try {
            SignedReceipt.fromJson(json)
        } catch (error: TollwayException) {
            throw TollwayException(TollwayErrorCode.INVALID_RECEIPT, "the $NAME header from $resource is not a Tollway receipt", error)
        }
    }
}
