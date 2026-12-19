package io.github.vegaforge.tollway.core

import java.util.Base64

/**
 * Base64 helpers matching `packages/core/src/encoding.ts` and the header rules
 * in `spec/http.md`. Decoders throw `invalid-signature-encoding`.
 */
public object Base64Codec {
    /** Base64 encodes 3 bytes as 4 characters; lengths are checked against this. */
    private const val QUANTUM = 4
    private val URL_ALPHABET = Regex("[A-Za-z0-9_-]*")
    private val STANDARD_PADDED = Regex("[A-Za-z0-9+/]*={0,2}")
    private val EITHER_ALPHABET = Regex("[A-Za-z0-9+/_-]*={0,2}")

    /** Unpadded base64url, the encoding of every Tollway-owned value. */
    @JvmStatic
    public fun encodeUrl(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    /** Strict unpadded base64url: refuses padding and the standard alphabet. */
    @JvmStatic
    public fun decodeUrl(text: String): ByteArray {
        if (!URL_ALPHABET.matches(text) || text.length % QUANTUM == 1) {
            throw TollwayException(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, "value is not unpadded base64url")
        }
        return Base64.getUrlDecoder().decode(text)
    }

    /** Padded standard base64, the alphabet of x402 headers. */
    @JvmStatic
    public fun encodeStandard(bytes: ByteArray): String = Base64.getEncoder().encodeToString(bytes)

    /** Strict padded standard base64: refuses the URL-safe alphabet. */
    @JvmStatic
    public fun decodeStandard(text: String): ByteArray {
        if (!STANDARD_PADDED.matches(text) || text.length % QUANTUM != 0) {
            throw TollwayException(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, "value is not padded base64")
        }
        return try {
            Base64.getDecoder().decode(text)
        } catch (error: IllegalArgumentException) {
            throw TollwayException(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, "value is not padded base64", error)
        }
    }

    /**
     * Either alphabet, padding optional. Tollway receipt decoders accept both
     * for compatibility (`spec/http.md`, "Encoding").
     */
    @JvmStatic
    public fun decodeEither(text: String): ByteArray {
        val bare = text.trimEnd('=')
        if (!EITHER_ALPHABET.matches(text) || bare.length % QUANTUM == 1 || text.length - bare.length > 2) {
            throw TollwayException(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, "value is not base64 or base64url")
        }
        val url = bare.replace('+', '-').replace('/', '_')
        return Base64.getUrlDecoder().decode(url)
    }
}
