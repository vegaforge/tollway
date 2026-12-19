package io.github.vegaforge.tollway.core

import io.github.vegaforge.tollway.core.json.CanonicalJson
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonElement

/**
 * Header names and codecs (`spec/http.md`). x402 headers are standard base64
 * JSON; Tollway-owned headers are base64url JSON. Every decoder throws
 * `invalid-signature-encoding` on malformed input.
 */
public object Headers {
    public const val PAYMENT_REQUIRED: String = "PAYMENT-REQUIRED"
    public const val PAYMENT_SIGNATURE: String = "PAYMENT-SIGNATURE"
    public const val PAYMENT_RESPONSE: String = "PAYMENT-RESPONSE"
    public const val TOLLWAY_RECEIPT: String = "TOLLWAY-RECEIPT"
    public const val TOLLWAY_QUOTE: String = "TOLLWAY-QUOTE"
    public const val TOLLWAY_CHANNEL: String = "TOLLWAY-CHANNEL"
    public const val WWW_AUTHENTICATE: String = "WWW-Authenticate"
    public const val AUTHORIZATION: String = "Authorization"

    private val MPP_SCHEME = Regex("^Payment\\s+\\S", RegexOption.IGNORE_CASE)

    /** Encodes an x402 value (`PAYMENT-REQUIRED`, `-SIGNATURE`, `-RESPONSE`) as standard base64 JSON. */
    @JvmStatic
    public fun encodeX402(value: JsonElement): String =
        Base64Codec.encodeStandard(CanonicalJson.stringify(value).toByteArray(Charsets.UTF_8))

    /** Decodes an x402 header; the base64url alphabet is refused. */
    @JvmStatic
    public fun decodeX402(value: String): JsonElement = json(Base64Codec.decodeStandard(value), "x402 header")

    /** Encodes a Tollway header (`TOLLWAY-RECEIPT`, `TOLLWAY-QUOTE`) as unpadded base64url JSON. */
    @JvmStatic
    public fun encodeTollway(value: JsonElement): String = Base64Codec.encodeUrl(CanonicalJson.stringify(value).toByteArray(Charsets.UTF_8))

    /** Decodes a Tollway header, accepting either base64 alphabet. */
    @JvmStatic
    public fun decodeTollway(value: String): JsonElement = json(Base64Codec.decodeEither(value), "Tollway header")

    private fun json(
        bytes: ByteArray,
        what: String,
    ): JsonElement {
        val decoder =
            Charsets.UTF_8
                .newDecoder()
                .onMalformedInput(java.nio.charset.CodingErrorAction.REPORT)
                .onUnmappableCharacter(java.nio.charset.CodingErrorAction.REPORT)
        val text =
            try {
                decoder.decode(java.nio.ByteBuffer.wrap(bytes)).toString()
            } catch (error: java.nio.charset.CharacterCodingException) {
                throw TollwayException(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, "invalid $what: not UTF-8", error)
            }
        return StrictJson.parse(text, TollwayErrorCode.INVALID_SIGNATURE_ENCODING)
    }

    /**
     * Case-insensitive header lookup. A repeated header resolves to its first
     * value; an empty list resolves to `null`.
     */
    @JvmStatic
    public fun read(
        headers: Map<String, List<String>>,
        name: String,
    ): String? =
        headers.entries
            .firstOrNull { it.key.equals(name, ignoreCase = true) }
            ?.value
            ?.firstOrNull()

    /**
     * The first `Payment <credential>` scheme in `Authorization`, matched
     * case-insensitively; other schemes are ignored.
     */
    @JvmStatic
    public fun readMppCredential(headers: Map<String, List<String>>): String? {
        val authorization = read(headers, AUTHORIZATION) ?: return null
        return authorization
            .split(',')
            .map { it.trim() }
            .firstOrNull { MPP_SCHEME.containsMatchIn(it) }
    }
}
