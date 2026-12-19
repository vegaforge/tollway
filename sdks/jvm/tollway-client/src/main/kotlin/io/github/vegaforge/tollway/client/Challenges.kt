package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Base64Codec
import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.stellar.sdk.Asset
import org.stellar.sdk.Network
import java.security.MessageDigest

/** Response headers as most HTTP libraries give them: names in any case, possibly repeated. */
public typealias HttpHeaders = Map<String, List<String>>

/**
 * Reads a 402 into one Tollway [PaymentOffer] before policy or routing sees
 * it, after packages/client/src/challenge.ts. A 402 can carry an x402 V2
 * `PAYMENT-REQUIRED` header and MPP `WWW-Authenticate: Payment` challenges at
 * once; every advertised model goes on the one offer, and terms that differ
 * between the formats are refused rather than guessed at.
 */
public object Challenges {
    /** The header an x402 V2 challenge rides in. */
    public const val PAYMENT_REQUIRED_HEADER: String = "PAYMENT-REQUIRED"

    /** The header an x402 V2 payment rides in. */
    public const val PAYMENT_SIGNATURE_HEADER: String = "PAYMENT-SIGNATURE"

    /** Separates a resource from the digest of the request body bound into it. */
    public const val BODY_DIGEST_SEPARATOR: String = "#body-sha256="

    private const val WWW_AUTHENTICATE = "WWW-Authenticate"
    private val INTEGER = Regex("[0-9]+")
    private val CONTRACT_ADDRESS = Regex("C[A-Z2-7]{55}")
    private val CLASSIC_ASSET = Regex("([A-Za-z0-9]{1,12}):(G[A-Z2-7]{55})")

    private data class Terms(
        val amount: String,
        val asset: String,
        val payTo: String,
    )

    /**
     * The offer a 402 makes for [resource] on [network]. Throws
     * `payment-failed` when a challenge header is malformed, when no
     * challenge fits the network, or when the formats disagree.
     */
    @JvmStatic
    public fun offer(
        headers: HttpHeaders,
        resource: String,
        network: StellarNetwork,
    ): PaymentOffer {
        val models = ArrayList<SettlementModel>()
        val x402 = x402Terms(headers, resource, network)
        if (x402 != null) models += SettlementModel.X402
        val mpp = MppChallenges.read(header(headers, WWW_AUTHENTICATE), network)
        var terms = x402
        mpp.charge?.let { charge ->
            val chargeTerms = Terms(charge.amount, charge.currency, charge.recipient)
            if (terms == null) {
                terms = chargeTerms
            } else {
                val known = terms
                val sameAsset = safeContract(known.asset, network) == charge.currency
                if (known.amount != charge.amount || known.payTo != charge.recipient || !sameAsset) {
                    fail("the 402 from $resource asks for different terms over x402 and MPP charge; refusing to pick one")
                }
            }
            models += SettlementModel.MPP_CHARGE
        }
        mpp.channelAmount?.let { channelAmount ->
            val known = terms ?: fail("the 402 from $resource offers only an MPP channel, which names no payee or asset")
            if (channelAmount != known.amount) {
                fail("the 402 from $resource asks for $channelAmount over an MPP channel and ${known.amount} otherwise")
            }
            models += SettlementModel.MPP_CHANNEL
        }
        val found = terms ?: fail("the 402 from $resource has no x402 or MPP challenge for Stellar ${network.wire}")
        return PaymentOffer(resource, found.amount, found.asset, found.payTo, network, models)
    }

    /**
     * The offer with the request body bound into its resource, when the x402
     * challenge names a body-bound resource. The digest is computed here and
     * compared before paying, so a service cannot sell a different body.
     */
    @JvmStatic
    @JvmOverloads
    public fun bindToBody(
        offer: PaymentOffer,
        headers: HttpHeaders,
        body: ByteArray = ByteArray(0),
    ): PaymentOffer {
        val advertised = challengedResource(headers) ?: return offer
        val at = advertised.lastIndexOf(BODY_DIGEST_SEPARATOR)
        if (at == -1) return offer
        val bound = bindBodyToResource(offer.resource, body)
        if (!bound.endsWith(advertised.substring(at))) {
            fail("the 402 from ${offer.resource} is for a different request body")
        }
        return offer.copy(resource = bound)
    }

    /** [resource] with the SHA-256 of [body] bound into it, as the gate's `bindBody` names it. */
    @JvmStatic
    public fun bindBodyToResource(
        resource: String,
        body: ByteArray,
    ): String = resource + BODY_DIGEST_SEPARATOR + Base64Codec.encodeUrl(MessageDigest.getInstance("SHA-256").digest(body))

    /**
     * The Soroban contract an offer asset names: a `C...` address as is,
     * `native`, or `CODE:ISSUER` as its Stellar Asset Contract.
     */
    @JvmStatic
    public fun assetContract(
        asset: String,
        network: StellarNetwork,
    ): String {
        if (CONTRACT_ADDRESS.matches(asset)) return asset
        val passphrase = if (network == StellarNetwork.MAINNET) Network.PUBLIC else Network.TESTNET
        if (asset == "native") return Asset.createNativeAsset().getContractId(passphrase)
        val classic =
            CLASSIC_ASSET.matchEntire(asset)
                ?: fail("the offer asset $asset is not a contract address, CODE:ISSUER or native")
        return Asset.createNonNativeAsset(classic.groupValues[1], classic.groupValues[2]).getContractId(passphrase)
    }

    /** Every value of [name], joined with `, ` as `fetch`'s `Headers.get` joins them; `null` when absent. */
    @JvmStatic
    public fun header(
        headers: HttpHeaders,
        name: String,
    ): String? {
        val values = headers.entries.filter { it.key.equals(name, ignoreCase = true) }.flatMap { it.value }
        return if (values.isEmpty()) null else values.joinToString(", ")
    }

    /** The decoded `PAYMENT-REQUIRED` object, or `payment-failed` naming [resource]. */
    internal fun paymentRequired(
        value: String,
        resource: String,
    ): JsonObject {
        val decoded = X402Codec.decodeObject(value, "Invalid payment required header", "Payment required header")
        if (decoded.isFailure) {
            fail("the $PAYMENT_REQUIRED_HEADER header from $resource is not valid x402: ${decoded.exceptionOrNull()?.message}")
        }
        return decoded.getOrThrow()
    }

    private fun x402Terms(
        headers: HttpHeaders,
        resource: String,
        network: StellarNetwork,
    ): Terms? {
        val value = header(headers, PAYMENT_REQUIRED_HEADER)?.takeIf { it.isNotEmpty() } ?: return null
        val required = paymentRequired(value, resource)
        val problems = X402Schema.paymentRequiredProblems(required)
        if (problems.isNotEmpty()) {
            fail("the $PAYMENT_REQUIRED_HEADER header from $resource is not an x402 V2 challenge: ${problems.joinToString("; ")}")
        }
        val option =
            (required["accepts"] as JsonArray)
                .map { it as JsonObject }
                .firstOrNull { it.text("scheme") == "exact" && it.text("network") == network.caip2 }
                ?: return null
        return Terms(option.text("amount")!!, option.text("asset")!!, option.text("payTo")!!)
    }

    private fun challengedResource(headers: HttpHeaders): String? {
        val value = header(headers, PAYMENT_REQUIRED_HEADER)?.takeIf { it.isNotEmpty() } ?: return null
        val decoded = X402Codec.decodeObject(value, "", "").getOrNull() ?: return null
        return ((decoded["resource"] as? JsonObject)?.get("url") as? JsonPrimitive)?.takeIf { it.isString }?.content
    }

    private fun safeContract(
        asset: String,
        network: StellarNetwork,
    ): String? =
        try {
            assetContract(asset, network)
        } catch (expected: TollwayException) {
            // An asset that maps to no contract cannot equal MPP's currency; the caller reports the mismatch.
            null
        }

    internal fun fail(message: String): Nothing = throw TollwayException(TollwayErrorCode.PAYMENT_FAILED, message)

    internal fun isInteger(value: String): Boolean = INTEGER.matches(value)
}

internal fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

/** x402's standard-base64 JSON header codec, after `@x402/core/http`. */
internal object X402Codec {
    private val BASE64 = Regex("[A-Za-z0-9+/]*={0,2}")

    /** Decodes a header as `decodePaymentRequiredHeader` does, failing with its messages. */
    fun decodeObject(
        value: String,
        invalid: String,
        label: String,
    ): Result<JsonObject> {
        if (!BASE64.matches(value)) return Result.failure(IllegalArgumentException(invalid))
        val json =
            try {
                StrictJson.parse(
                    String(
                        java.util.Base64
                            .getDecoder()
                            .decode(value),
                        Charsets.UTF_8,
                    ),
                )
            } catch (failure: IllegalArgumentException) {
                return Result.failure(failure)
            } catch (failure: TollwayException) {
                return Result.failure(failure)
            }
        return if (json is JsonObject) {
            Result.success(
                json,
            )
        } else {
            Result.failure(IllegalArgumentException("$label must decode to a JSON object"))
        }
    }

    /** Standard base64 of [json], as `encodePaymentSignatureHeader` writes it. */
    fun encode(json: String): String =
        java.util.Base64
            .getEncoder()
            .encodeToString(json.toByteArray(Charsets.UTF_8))
}

/** The parts of an x402 V2 `PaymentRequired` the offer is built from, checked as challenge.ts checks them. */
internal object X402Schema {
    private const val MAX_SAFE_INTEGER = 9_007_199_254_740_991.0

    fun paymentRequiredProblems(required: JsonObject): List<String> {
        val problems = ArrayList<String>()
        val version = required["x402Version"]
        if (!(version is JsonPrimitive && !version.isString && version.content.toBigDecimalOrNull()?.compareTo(2.toBigDecimal()) == 0)) {
            problems += "x402Version Invalid input: expected 2"
        }
        val accepts = required["accepts"]
        when {
            accepts !is JsonArray -> problems += "accepts Invalid input: expected array, received ${typeOf(accepts)}"
            accepts.isEmpty() -> problems += "accepts Too small: expected array to have >=1 items"
            else -> accepts.forEachIndexed { index, option -> problems += requirementProblems(option, "accepts.$index") }
        }
        return problems
    }

    private fun requirementProblems(
        option: JsonElement,
        path: String,
    ): List<String> {
        if (option !is JsonObject) return listOf("$path Invalid input: expected object, received ${typeOf(option)}")
        val problems = ArrayList<String>()
        for (field in listOf("scheme", "network", "asset")) problems += nonEmpty(option, field, path)
        val amount = option["amount"]
        if (amount !is JsonPrimitive || !amount.isString) {
            problems += "$path.amount Invalid input: expected string, received ${typeOf(amount)}"
        } else if (!Challenges.isInteger(amount.content)) {
            problems += "$path.amount must be an integer string in base units"
        }
        problems += nonEmpty(option, "payTo", path)
        val timeout = option["maxTimeoutSeconds"]
        val seconds = (timeout as? JsonPrimitive)?.takeUnless { it.isString }?.content?.toDoubleOrNull()
        when {
            typeOf(timeout) != "number" -> {
                problems += "$path.maxTimeoutSeconds Invalid input: expected number, received ${typeOf(timeout)}"
            }

            seconds == null || seconds != Math.floor(seconds) || Math.abs(seconds) > MAX_SAFE_INTEGER -> {
                problems += "$path.maxTimeoutSeconds Invalid input: expected int, received number"
            }

            seconds <= 0 -> {
                problems += "$path.maxTimeoutSeconds Too small: expected number to be >0"
            }
        }
        return problems
    }

    private fun nonEmpty(
        option: JsonObject,
        field: String,
        path: String,
    ): List<String> {
        val value = option[field]
        return when {
            value !is JsonPrimitive || !value.isString -> listOf("$path.$field Invalid input: expected string, received ${typeOf(value)}")
            value.content.isEmpty() -> listOf("$path.$field Too small: expected string to have >=1 characters")
            else -> emptyList()
        }
    }

    fun typeOf(value: JsonElement?): String =
        when {
            value == null -> "undefined"
            value is JsonObject -> "object"
            value is JsonArray -> "array"
            value is JsonPrimitive && value.isString -> "string"
            value.toString() == "null" -> "null"
            value.toString() == "true" || value.toString() == "false" -> "boolean"
            else -> "number"
        }
}
