package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Base64Codec
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonObject

/**
 * MPP `WWW-Authenticate: Payment` challenges, read the way `mppx`'s
 * `Challenge.fromResponseList` reads them (mppx 0.8.19): the header may hold
 * several schemes, each `Payment` scheme is a list of auth-params, and
 * `request` is base64url JSON. A header with no `Payment` scheme, or one that
 * does not parse, is not an MPP offer and is ignored, as challenge.ts does.
 */
internal object MppChallenges {
    private const val SCHEME = "Payment"
    private const val MAX_REQUEST_LENGTH = 16 * 1024
    private const val HEX_DIGITS = 4
    private const val HEX_RADIX = 16
    private val METHOD = Regex("[a-z][a-z0-9:_-]*")
    private val TOKEN_CHAR = Regex("[A-Za-z0-9_-]")
    private val DIGEST = Regex("^sha-256=.*")
    private val INTEGER = Regex("[0-9]+")

    data class Charge(
        val amount: String,
        val currency: String,
        val recipient: String,
    )

    data class Offer(
        val charge: Charge? = null,
        val channelAmount: String? = null,
    )

    private data class Challenge(
        val method: String,
        val intent: String,
        val request: JsonObject,
    )

    /** `@stellar/mpp`'s channel method names networks `testnet` and `public`. */
    private fun channelNetworks(network: StellarNetwork): Set<String> =
        if (network == StellarNetwork.MAINNET) setOf("public", "stellar:pubnet") else setOf("testnet", "stellar:testnet")

    fun read(
        header: String?,
        network: StellarNetwork,
    ): Offer {
        if (header == null) return Offer()
        val challenges =
            try {
                deserializeList(header)
            } catch (expected: IllegalArgumentException) {
                // Not a Payment challenge; nothing for the MPP models here.
                return Offer()
            }
        var charge: Charge? = null
        var channelAmount: String? = null
        for (challenge in challenges) {
            if (challenge.method != "stellar") continue
            if (challenge.intent == "charge" && charge == null) {
                charge = chargeOf(challenge.request, network)
            } else if (challenge.intent == "channel" && channelAmount == null) {
                channelAmount = channelAmountOf(challenge.request, network)
            }
        }
        return Offer(charge, channelAmount)
    }

    private fun chargeOf(
        request: JsonObject,
        network: StellarNetwork,
    ): Charge? {
        val amount = request.text("amount")?.takeIf { INTEGER.matches(it) } ?: return null
        val currency = request.text("currency")?.takeIf { it.isNotEmpty() } ?: return null
        val recipient = request.text("recipient")?.takeIf { it.isNotEmpty() } ?: return null
        val details = request["methodDetails"]
        // The charge settler requires the network to be named, so a challenge without it is not payable.
        if (details !is JsonObject) return null
        return if (details.text("network") == network.caip2) Charge(amount, currency, recipient) else null
    }

    private fun channelAmountOf(
        request: JsonObject,
        network: StellarNetwork,
    ): String? {
        val amount = request.text("amount")?.takeIf { INTEGER.matches(it) } ?: return null
        if (request.text("channel").isNullOrEmpty()) return null
        val named = (request["methodDetails"] as? JsonObject)?.text("network") ?: return null
        return if (named in channelNetworks(network)) amount else null
    }

    private fun deserializeList(value: String): List<Challenge> {
        val starts = schemeStarts(value)
        require(starts.isNotEmpty()) { "No Payment schemes found." }
        return starts.mapIndexed { i, start ->
            val end = if (i + 1 < starts.size) starts[i + 1] else value.length
            deserialize(value.substring(start, end).replace(Regex(",\\s*$"), ""))
        }
    }

    private fun deserialize(chunk: String): Challenge {
        var paramsStart = SCHEME.length
        while (paramsStart < chunk.length && chunk[paramsStart].isWhitespace()) paramsStart++
        val params = authParams(chunk.substring(paramsStart))
        val request = requireNotNull(params["request"]) { "Missing request parameter." }
        require(request.length <= MAX_REQUEST_LENGTH) { "Request parameter too large." }
        val method = requireNotNull(params["method"]) { "Missing method." }
        require(METHOD.matches(method)) { "Invalid method." }
        require(!params["id"].isNullOrEmpty()) { "Missing id." }
        requireNotNull(params["realm"]) { "Missing realm." }
        val intent = requireNotNull(params["intent"]) { "Missing intent." }
        params["digest"]?.let { require(DIGEST.matches(it)) { "Invalid digest format" } }
        params["expires"]?.let { require(isDatetime(it)) { "Invalid expires." } }
        val decoded =
            try {
                StrictJson.parse(String(Base64Codec.decodeEither(request), Charsets.UTF_8))
            } catch (failure: TollwayException) {
                throw IllegalArgumentException("Invalid request parameter.", failure)
            }
        require(decoded is JsonObject) { "Request must be an object." }
        return Challenge(method, intent, decoded)
    }

    private fun isDatetime(value: String): Boolean = runCatching { java.time.OffsetDateTime.parse(value) }.isSuccess

    /** Auth-params with escaped quoted-string values; duplicate parameters are refused. */
    private fun authParams(input: String): Map<String, String> {
        val result = LinkedHashMap<String, String>()
        var i = skip(input, 0) { it.isWhitespace() || it == ',' }
        while (i < input.length) {
            val keyEnd = skip(input, i) { TOKEN_CHAR.matches(it.toString()) }
            val key = input.substring(i, keyEnd).lowercase()
            require(key.isNotEmpty()) { "Malformed auth-param." }
            val equals = skip(input, keyEnd) { it.isWhitespace() }
            // No '=' after a token: this is likely another auth scheme.
            if (equals >= input.length || input[equals] != '=') break
            val (value, next) = paramValue(input, skip(input, equals + 1) { it.isWhitespace() })
            require(key !in result) { "Duplicate parameter: $key" }
            result[key] = value
            i = skip(input, next) { it.isWhitespace() || it == ',' }
        }
        return result
    }

    /** The first index at or after [from] whose character fails [predicate]. */
    private inline fun skip(
        input: String,
        from: Int,
        predicate: (Char) -> Boolean,
    ): Int {
        var i = from
        while (i < input.length && predicate(input[i])) i++
        return i
    }

    private fun paramValue(
        input: String,
        start: Int,
    ): Pair<String, Int> {
        if (start < input.length && input[start] == '"') return quotedValue(input, start + 1)
        var i = start
        while (i < input.length && input[i] != ',') i++
        return input.substring(start, i).trim() to i
    }

    private fun quotedValue(
        input: String,
        start: Int,
    ): Pair<String, Int> {
        val out = StringBuilder()
        var i = start
        while (i < input.length) {
            val char = input[i++]
            when {
                char == '\\' && i < input.length -> {
                    val hex =
                        if (input[i] == 'u' &&
                            i + 1 + HEX_DIGITS <= input.length
                        ) {
                            input.substring(i + 1, i + 1 + HEX_DIGITS)
                        } else {
                            null
                        }
                    if (hex != null && hex.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) {
                        out.append(hex.toInt(HEX_RADIX).toChar())
                        i += 1 + HEX_DIGITS
                    } else {
                        out.append(input[i++])
                    }
                }

                char == '"' -> {
                    return out.toString() to i
                }

                else -> {
                    out.append(char)
                }
            }
        }
        throw IllegalArgumentException("Unterminated quoted-string.")
    }

    /** Where each `Payment` scheme starts, ignoring quoted-string contents. */
    private fun schemeStarts(value: String): List<Int> {
        val starts = ArrayList<Int>()
        var inQuotes = false
        var escaped = false
        for (i in value.indices) {
            val char = value[i]
            val quoted = inQuotes
            when {
                !quoted -> inQuotes = char == '"'
                escaped -> escaped = false
                char == '\\' -> escaped = true
                char == '"' -> inQuotes = false
            }
            val outsideQuotes = !quoted && char != '"'
            if (outsideQuotes && startsScheme(value, i) && afterSchemeBoundary(value, i)) starts += i
        }
        return starts
    }

    /** True when only whitespace separates [index] from the start or from a comma before it. */
    private fun afterSchemeBoundary(
        value: String,
        index: Int,
    ): Boolean {
        var boundary = index - 1
        while (boundary >= 0 && value[boundary].isWhitespace()) boundary--
        return boundary < 0 || value[boundary] == ','
    }

    private fun startsScheme(
        value: String,
        index: Int,
    ): Boolean {
        if (!value.regionMatches(index, SCHEME, 0, SCHEME.length, ignoreCase = true)) return false
        val next = value.getOrNull(index + SCHEME.length)
        return next != null && next.isWhitespace()
    }
}
