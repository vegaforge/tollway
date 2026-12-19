package io.github.vegaforge.tollway.core

import io.github.vegaforge.tollway.core.json.CanonicalJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import java.math.BigInteger
import java.security.MessageDigest

/**
 * What a service declares about a paid resource: Tollway's view of a 402
 * challenge (`packages/core/src/types.ts`, `PaymentOffer`).
 *
 * [amount] is an integer string in the asset's smallest unit; [amountValue]
 * gives it as a [BigInteger].
 */
public data class PaymentOffer
    @JvmOverloads
    constructor(
        val resource: String,
        val amount: String,
        val asset: String,
        val payTo: String,
        val network: StellarNetwork,
        val models: List<SettlementModel>,
        val mppSessionSupported: Boolean? = null,
        val facilitatorUrl: String? = null,
        val quote: String? = null,
    ) {
        init {
            if (!Amounts.isAmount(amount)) reject("amount must be an integer string in base units")
            if (models.isEmpty()) reject("models must be a non-empty list of settlement models")
        }

        /** [amount] as a [BigInteger]. */
        public val amountValue: BigInteger get() = Amounts.parse(amount)

        /** The JSON object for this offer, omitting unset optional fields. */
        public fun toJson(): JsonObject =
            JsonObject(
                buildMap {
                    put("resource", JsonPrimitive(resource))
                    put("amount", JsonPrimitive(amount))
                    put("asset", JsonPrimitive(asset))
                    put("payTo", JsonPrimitive(payTo))
                    put("network", JsonPrimitive(network.wire))
                    put("models", JsonArray(models.map { JsonPrimitive(it.wire) }))
                    mppSessionSupported?.let { put("mppSessionSupported", JsonPrimitive(it)) }
                    facilitatorUrl?.let { put("facilitatorUrl", JsonPrimitive(it)) }
                    quote?.let { put("quote", JsonPrimitive(it)) }
                },
            )

        /** `offerHash` of this offer; see [OfferHash.hash]. */
        public fun hash(): String = OfferHash.hash(this)

        public companion object {
            private val FIELDS =
                setOf("resource", "amount", "asset", "payTo", "network", "models", "mppSessionSupported", "facilitatorUrl", "quote")

            private fun reject(detail: String): Nothing = throw TollwayException(TollwayErrorCode.OFFER_REJECTED, "invalid offer: $detail")

            /**
             * Parses an offer object, validating every field and refusing
             * unknown keys with `offer-rejected`.
             */
            @JvmStatic
            public fun fromJson(json: JsonElement): PaymentOffer {
                if (json !is JsonObject) reject("must be a JSON object")
                (json.keys - FIELDS).firstOrNull()?.let { reject("unknown key \"$it\"") }
                val network = string(json, "network")
                val modelsJson = json["models"] as? JsonArray ?: reject("models must be a list")
                return PaymentOffer(
                    resource = string(json, "resource"),
                    amount = string(json, "amount"),
                    asset = string(json, "asset"),
                    payTo = string(json, "payTo"),
                    network = StellarNetwork.fromWire(network) ?: reject("network \"$network\" is not testnet or mainnet"),
                    models =
                        modelsJson.map { model ->
                            val wire = (model as? JsonPrimitive)?.takeIf { it.isString }?.content
                            wire?.let { SettlementModel.fromWire(it) } ?: reject("unknown settlement model $model")
                        },
                    mppSessionSupported =
                        json["mppSessionSupported"]?.let {
                            (it as? JsonPrimitive)?.takeIf { p -> !p.isString }?.booleanOrNull
                                ?: reject("mppSessionSupported must be a boolean")
                        },
                    facilitatorUrl = optionalString(json, "facilitatorUrl"),
                    quote = optionalString(json, "quote"),
                )
            }

            private fun string(
                json: JsonObject,
                field: String,
            ): String = optionalString(json, field) ?: reject("$field is missing")

            private fun optionalString(
                json: JsonObject,
                field: String,
            ): String? {
                val value = json[field] ?: return null
                return (value as? JsonPrimitive)?.takeIf { it.isString }?.content ?: reject("$field must be a string")
            }
        }
    }

/**
 * `offerHash`: base64url (no padding) of SHA-256 over the RFC 8785 canonical
 * JSON of the offer's fields (`spec/offer.md`). Binds a v2 receipt to the
 * exact terms offered.
 */
public object OfferHash {
    private val REQUIRED = listOf("resource", "amount", "asset", "payTo", "network", "models")
    private val OPTIONAL = listOf("mppSessionSupported", "facilitatorUrl", "quote")

    /** `offerHash` of a typed offer. */
    @JvmStatic
    public fun hash(offer: PaymentOffer): String = hash(offer.toJson())

    /**
     * `offerHash` of an offer object. Only the offer fields are hashed, in the
     * order `spec/offer.md` gives; a missing required field is `offer-rejected`.
     */
    @JvmStatic
    public fun hash(offer: JsonObject): String {
        val projection = LinkedHashMap<String, JsonElement>()
        for (field in REQUIRED) {
            projection[field] = offer[field] ?: throw TollwayException(TollwayErrorCode.OFFER_REJECTED, "offer has no $field")
        }
        for (field in OPTIONAL) offer[field]?.let { projection[field] = it }
        val digest = MessageDigest.getInstance("SHA-256").digest(CanonicalJson.canonicalBytes(JsonObject(projection)))
        return Base64Codec.encodeUrl(digest)
    }
}
