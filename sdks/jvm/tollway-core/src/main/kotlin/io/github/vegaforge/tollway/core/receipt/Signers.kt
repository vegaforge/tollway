package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.Base64Codec
import java.security.PrivateKey

/** Signs the canonical bytes of a receipt body. */
public interface ReceiptSigner {
    /** The key id written to `signature.keyId`. */
    public val keyId: String

    /** The algorithm written to `signature.algorithm`. */
    public val algorithm: String

    /** The raw signature over [message]. */
    public fun sign(message: ByteArray): ByteArray
}

/**
 * Ed25519 signer. [publicKey] is the raw 32-byte key; the default [keyId]
 * is its base64url form, as in TypeScript.
 */
public class Ed25519Signer private constructor(
    private val privateKey: PrivateKey,
    public val publicKey: ByteArray,
    keyId: String?,
) : ReceiptSigner {
    override val keyId: String = keyId ?: Base64Codec.encodeUrl(publicKey)
    override val algorithm: String = ReceiptAlgorithms.ED25519

    override fun sign(message: ByteArray): ByteArray = ReceiptAlgorithms.ed25519Sign(privateKey, message)

    /** The public half as an RFC 8037 JWK key-set entry. */
    public fun publicJwk(): Map<String, String> =
        mapOf(
            "kty" to "OKP",
            "crv" to ReceiptAlgorithms.ED25519,
            "x" to Base64Codec.encodeUrl(publicKey),
            "kid" to keyId,
            "alg" to ReceiptAlgorithms.EDDSA,
            "use" to "sig",
        )

    public companion object {
        /** A signer for a 32-byte RFC 8032 seed. Throws `invalid-signing-key` on a wrong length. */
        @JvmStatic
        @JvmOverloads
        public fun fromSeed(
            seed: ByteArray,
            keyId: String? = null,
        ): Ed25519Signer {
            val (private, public) = ReceiptAlgorithms.ed25519FromSeed(seed)
            return Ed25519Signer(private, public, keyId)
        }

        /** A signer for a base64url seed. */
        @JvmStatic
        @JvmOverloads
        public fun fromSeed(
            seed: String,
            keyId: String? = null,
        ): Ed25519Signer = fromSeed(Base64Codec.decodeUrl(seed), keyId)
    }
}

/** ECDSA P-256 (ES256) signer; signatures are 64-byte P1363 with low `s`. */
public class EcdsaP256Signer private constructor(
    private val privateKey: PrivateKey,
    /** Public x coordinate, 32 bytes big-endian. */
    public val x: ByteArray,
    /** Public y coordinate, 32 bytes big-endian. */
    public val y: ByteArray,
    override val keyId: String,
) : ReceiptSigner {
    override val algorithm: String = ReceiptAlgorithms.ES256

    override fun sign(message: ByteArray): ByteArray = ReceiptAlgorithms.es256Sign(privateKey, message)

    /** The public half as an RFC 7517 P-256 JWK key-set entry. */
    public fun publicJwk(): Map<String, String> =
        mapOf(
            "kty" to "EC",
            "crv" to "P-256",
            "x" to Base64Codec.encodeUrl(x),
            "y" to Base64Codec.encodeUrl(y),
            "kid" to keyId,
            "alg" to ReceiptAlgorithms.ES256,
            "use" to "sig",
        )

    public companion object {
        /** A signer from the JWK private scalar `d` and public `x`, `y` (all base64url). */
        @JvmStatic
        public fun fromJwk(
            d: String,
            x: String,
            y: String,
            keyId: String,
        ): EcdsaP256Signer =
            EcdsaP256Signer(
                ReceiptAlgorithms.p256PrivateKey(Base64Codec.decodeUrl(d)),
                Base64Codec.decodeUrl(x),
                Base64Codec.decodeUrl(y),
                keyId,
            )
    }
}
