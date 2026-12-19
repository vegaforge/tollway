package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import java.math.BigInteger
import java.security.AlgorithmParameters
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.PrivateKey
import java.security.PublicKey
import java.security.SecureRandom
import java.security.Signature
import java.security.interfaces.EdECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPrivateKeySpec
import java.security.spec.ECPublicKeySpec
import java.security.spec.EdECPoint
import java.security.spec.EdECPublicKeySpec
import java.security.spec.NamedParameterSpec

/**
 * Receipt signature algorithms (`packages/core/src/receipt/algorithms.ts`),
 * all from the JDK's own providers: Ed25519 (JDK 15+) and ECDSA P-256 in IEEE
 * P1363 `r || s` form. No third-party crypto library is involved.
 */
public object ReceiptAlgorithms {
    public const val ED25519: String = "Ed25519"
    public const val EDDSA: String = "EdDSA"
    public const val ES256: String = "ES256"

    /** Every algorithm name a receipt may carry. */
    @JvmField
    public val ALL: List<String> = listOf(ED25519, EDDSA, ES256)

    internal const val ED25519_KEY_BYTES = 32
    internal const val ED25519_SIGNATURE_BYTES = 64
    internal const val P256_SCALAR_BYTES = 32
    internal const val P256_SIGNATURE_BYTES = 64
    private const val ED25519_SIGN_BIT = 0x80
    private const val ED25519_Y_MASK = 0x7f

    internal val P256_N = BigInteger("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551", 16)
    private val P256_HALF_N: BigInteger = P256_N.shiftRight(1)

    private val P256: ECParameterSpec by lazy {
        AlgorithmParameters
            .getInstance("EC")
            .apply { init(ECGenParameterSpec("secp256r1")) }
            .getParameterSpec(ECParameterSpec::class.java)
    }

    /** Folds `Ed25519` and `EdDSA` into one name, so they compare equal. */
    @JvmStatic
    public fun canonical(name: String): String = if (name == ED25519) EDDSA else name

    /** True when [name] is a supported receipt algorithm. */
    @JvmStatic
    public fun isSupported(name: String): Boolean = name in ALL

    /**
     * Rewrites a P1363 P-256 signature so `s <= n/2`. Signers emit only
     * low-s; verifiers refuse high-s, so a signature has one valid form.
     */
    @JvmStatic
    public fun normaliseLowS(signature: ByteArray): ByteArray {
        if (signature.size != P256_SIGNATURE_BYTES) {
            throw TollwayException(
                TollwayErrorCode.INVALID_SIGNATURE_ENCODING,
                "P1363 ECDSA P-256 signature must be $P256_SIGNATURE_BYTES bytes, got ${signature.size}",
            )
        }
        val s = BigInteger(1, signature.copyOfRange(P256_SCALAR_BYTES, P256_SIGNATURE_BYTES))
        if (s <= P256_HALF_N) return signature
        return signature.copyOfRange(0, P256_SCALAR_BYTES) + scalar(P256_N - s)
    }

    internal fun isHighS(signature: ByteArray): Boolean =
        BigInteger(1, signature.copyOfRange(P256_SCALAR_BYTES, P256_SIGNATURE_BYTES)) > P256_HALF_N

    internal fun scalar(value: BigInteger): ByteArray {
        val raw = value.toByteArray().dropWhile { it == 0.toByte() }.toByteArray()
        require(raw.size <= P256_SCALAR_BYTES) { "scalar too large" }
        return ByteArray(P256_SCALAR_BYTES - raw.size) + raw
    }

    // --- Ed25519 ----------------------------------------------------------

    /** The JDK private key for a 32-byte RFC 8032 seed, and its raw public key. */
    internal fun ed25519FromSeed(seed: ByteArray): Pair<PrivateKey, ByteArray> {
        if (seed.size != ED25519_KEY_BYTES) {
            throw TollwayException(TollwayErrorCode.INVALID_SIGNING_KEY, "Ed25519 seed must be 32 bytes, got ${seed.size}")
        }
        // The JDK has no "public key from seed" call. Its key generator reads the
        // seed from the SecureRandom it is given, so a random that returns exactly
        // this seed derives the matching pair.
        val generator = KeyPairGenerator.getInstance(ED25519)
        generator.initialize(NamedParameterSpec.ED25519, FixedBytesRandom(seed))
        val pair = generator.generateKeyPair()
        return pair.private to ed25519Raw(pair.public as EdECPublicKey)
    }

    /** RFC 8032 encoding of a public point: little-endian y, top bit = x is odd. */
    private fun ed25519Raw(key: EdECPublicKey): ByteArray {
        val y =
            key.point.y
                .toByteArray()
                .reversedArray()
        val out = ByteArray(ED25519_KEY_BYTES)
        y.copyInto(out, 0, 0, minOf(y.size, ED25519_KEY_BYTES))
        if (key.point.isXOdd) out[ED25519_KEY_BYTES - 1] = (out[ED25519_KEY_BYTES - 1].toInt() or ED25519_SIGN_BIT).toByte()
        return out
    }

    internal fun ed25519PublicKey(raw: ByteArray): PublicKey {
        require(raw.size == ED25519_KEY_BYTES) { "Ed25519 public key must be 32 bytes" }
        val bytes = raw.copyOf()
        val xOdd = (bytes[ED25519_KEY_BYTES - 1].toInt() and ED25519_SIGN_BIT) != 0
        bytes[ED25519_KEY_BYTES - 1] = (bytes[ED25519_KEY_BYTES - 1].toInt() and ED25519_Y_MASK).toByte()
        val y = BigInteger(1, bytes.reversedArray())
        return KeyFactory.getInstance(ED25519).generatePublic(EdECPublicKeySpec(NamedParameterSpec.ED25519, EdECPoint(xOdd, y)))
    }

    internal fun ed25519Sign(
        key: PrivateKey,
        message: ByteArray,
    ): ByteArray =
        Signature.getInstance(ED25519).run {
            initSign(key)
            update(message)
            sign()
        }

    /** False for any malformed key or signature; never throws. */
    internal fun ed25519Verify(
        publicKey: ByteArray,
        signature: ByteArray,
        message: ByteArray,
    ): Boolean {
        if (publicKey.size != ED25519_KEY_BYTES || signature.size != ED25519_SIGNATURE_BYTES) return false
        return try {
            Signature.getInstance(ED25519).run {
                initVerify(ed25519PublicKey(publicKey))
                update(message)
                verify(signature)
            }
        } catch (expected: GeneralSecurityException) {
            false
        } catch (expected: IllegalArgumentException) {
            false
        }
    }

    // --- ES256 ------------------------------------------------------------

    internal fun p256PrivateKey(d: ByteArray): PrivateKey =
        KeyFactory.getInstance("EC").generatePrivate(ECPrivateKeySpec(BigInteger(1, d), P256))

    internal fun p256PublicKey(
        x: ByteArray,
        y: ByteArray,
    ): PublicKey = KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(ECPoint(BigInteger(1, x), BigInteger(1, y)), P256))

    internal fun es256Sign(
        key: PrivateKey,
        message: ByteArray,
    ): ByteArray =
        normaliseLowS(
            Signature.getInstance("SHA256withECDSAinP1363Format").run {
                initSign(key)
                update(message)
                sign()
            },
        )

    /** Low-s P1363 ES256 verification. False for anything malformed; never throws. */
    internal fun es256Verify(
        x: ByteArray,
        y: ByteArray,
        signature: ByteArray,
        message: ByteArray,
    ): Boolean {
        if (signature.size != P256_SIGNATURE_BYTES || x.size != P256_SCALAR_BYTES || y.size != P256_SCALAR_BYTES) return false
        if (isHighS(signature)) return false
        val r = BigInteger(1, signature.copyOfRange(0, P256_SCALAR_BYTES))
        val s = BigInteger(1, signature.copyOfRange(P256_SCALAR_BYTES, P256_SIGNATURE_BYTES))
        if (r.signum() == 0 || r >= P256_N || s.signum() == 0) return false
        return try {
            Signature.getInstance("SHA256withECDSAinP1363Format").run {
                initVerify(p256PublicKey(x, y))
                update(message)
                verify(signature)
            }
        } catch (expected: GeneralSecurityException) {
            false
        }
    }

    /** A [SecureRandom] that yields one fixed byte string, for key derivation only. */
    private class FixedBytesRandom(
        private val bytes: ByteArray,
    ) : SecureRandom() {
        override fun nextBytes(out: ByteArray) {
            require(out.size == bytes.size) { "unexpected read of ${out.size} bytes" }
            bytes.copyInto(out)
        }
    }
}
