package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.Amounts
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.math.BigInteger
import java.time.Instant

/**
 * How a payment settled. `x402` and `mpp-charge` settle by [Transaction];
 * `mpp-channel` by [ChannelCommitment] (`spec/receipt.md`).
 */
public sealed interface SettlementReference {
    /** The wire `kind`. */
    public val kind: String

    /** The JSON object of this reference. */
    public fun toJson(): JsonObject

    /** A Stellar transaction. */
    public data class Transaction(
        val txHash: String,
    ) : SettlementReference {
        override val kind: String get() = "transaction"

        override fun toJson(): JsonObject = JsonObject(mapOf("kind" to JsonPrimitive(kind), "txHash" to JsonPrimitive(txHash)))
    }

    /** A signed commitment on a one-way payment channel. */
    public data class ChannelCommitment(
        val channelId: String,
        val sequence: Long,
    ) : SettlementReference {
        override val kind: String get() = "channel-commitment"

        override fun toJson(): JsonObject =
            JsonObject(
                mapOf("kind" to JsonPrimitive(kind), "channelId" to JsonPrimitive(channelId), "sequence" to JsonPrimitive(sequence)),
            )
    }
}

/**
 * A receipt body, v1 or v2. A v2 body also carries [offerHash] and [method],
 * and optionally [expiresAt]; a v1 body has all three `null`. Build one with
 * [ReceiptBody.v1] or [ReceiptBody.v2]; both validate as the wire schema does.
 */
@ConsistentCopyVisibility
public data class ReceiptBody internal constructor(
    val version: Int,
    val id: String,
    val payer: String,
    val payee: String,
    val amount: String,
    val asset: String,
    val resource: String,
    val model: SettlementModel,
    val settlement: SettlementReference,
    val network: StellarNetwork,
    val issuedAt: String,
    val offerHash: String?,
    val method: String?,
    val expiresAt: String?,
) {
    /** [amount] as a [BigInteger]. */
    public val amountValue: BigInteger get() = Amounts.parse(amount)

    /** [issuedAt] as an [Instant]. */
    public val issuedAtInstant: Instant get() = Instant.parse(issuedAt)

    /** The JSON object of this body: the value whose canonical bytes are signed. */
    public fun toJson(): JsonObject =
        JsonObject(
            buildMap<String, JsonElement> {
                put("version", JsonPrimitive(version))
                put("id", JsonPrimitive(id))
                put("payer", JsonPrimitive(payer))
                put("payee", JsonPrimitive(payee))
                put("amount", JsonPrimitive(amount))
                put("asset", JsonPrimitive(asset))
                put("resource", JsonPrimitive(resource))
                put("model", JsonPrimitive(model.wire))
                put("settlement", settlement.toJson())
                put("network", JsonPrimitive(network.wire))
                put("issuedAt", JsonPrimitive(issuedAt))
                offerHash?.let { put("offerHash", JsonPrimitive(it)) }
                method?.let { put("method", JsonPrimitive(it)) }
                expiresAt?.let { put("expiresAt", JsonPrimitive(it)) }
            },
        )

    public companion object {
        /** A validated v1 body. Throws `invalid-receipt` when a field breaks the schema. */
        @Suppress("LongParameterList") // One parameter per wire field of a v1 body.
        @JvmStatic
        public fun v1(
            id: String,
            payer: String,
            payee: String,
            amount: String,
            asset: String,
            resource: String,
            model: SettlementModel,
            settlement: SettlementReference,
            network: StellarNetwork,
            issuedAt: Instant,
        ): ReceiptBody =
            ReceiptSchema.validateBody(
                ReceiptBody(
                    1,
                    id,
                    payer,
                    payee,
                    amount,
                    asset,
                    resource,
                    model,
                    settlement,
                    network,
                    Timestamps.format(issuedAt),
                    null,
                    null,
                    null,
                ),
            )

        /** A validated v2 body bound to [offerHash] and the HTTP [method]. */
        @Suppress("LongParameterList") // One parameter per wire field of a v2 body.
        @JvmStatic
        @JvmOverloads
        public fun v2(
            id: String,
            payer: String,
            payee: String,
            amount: String,
            asset: String,
            resource: String,
            model: SettlementModel,
            settlement: SettlementReference,
            network: StellarNetwork,
            issuedAt: Instant,
            offerHash: String,
            method: String,
            expiresAt: Instant? = null,
        ): ReceiptBody =
            ReceiptSchema.validateBody(
                ReceiptBody(
                    2,
                    id,
                    payer,
                    payee,
                    amount,
                    asset,
                    resource,
                    model,
                    settlement,
                    network,
                    Timestamps.format(issuedAt),
                    offerHash,
                    method,
                    expiresAt?.let(Timestamps::format),
                ),
            )
    }
}

/** The signature envelope of a receipt. */
public data class ReceiptSignature(
    val keyId: String,
    val algorithm: String,
    val value: String,
) {
    /** The JSON object of this signature. */
    public fun toJson(): JsonObject =
        JsonObject(mapOf("keyId" to JsonPrimitive(keyId), "algorithm" to JsonPrimitive(algorithm), "value" to JsonPrimitive(value)))
}

/** A receipt body with its signature: the value of `TOLLWAY-RECEIPT`. */
public data class SignedReceipt(
    val receipt: ReceiptBody,
    val signature: ReceiptSignature,
) {
    /** The JSON object `{receipt, signature}`. */
    public fun toJson(): JsonObject = JsonObject(mapOf("receipt" to receipt.toJson(), "signature" to signature.toJson()))

    public companion object {
        /**
         * Parses a signed receipt strictly: unknown keys anywhere, wrong types,
         * a settlement kind that does not fit the model, or a v2 `expiresAt`
         * not after `issuedAt` all fail with `corrupt-receipt`.
         */
        @JvmStatic
        public fun fromJson(json: JsonElement): SignedReceipt = ReceiptSchema.parseSigned(json)
    }
}

/** UTC timestamps in the receipt format: ISO 8601 with milliseconds and `Z`. */
internal object Timestamps {
    private val ISO = Regex("\\d{4}-\\d{2}-\\d{2}T\\d{2}:\\d{2}:\\d{2}(?:\\.\\d+)?Z")

    fun format(instant: Instant): String {
        val millis = instant.toEpochMilli()
        return java.time.format.DateTimeFormatter
            .ofPattern("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'")
            .withZone(java.time.ZoneOffset.UTC)
            .format(Instant.ofEpochMilli(millis))
    }

    fun parse(text: String): Instant? {
        if (!ISO.matches(text)) return null
        return runCatching { Instant.parse(text) }.getOrNull()
    }
}
