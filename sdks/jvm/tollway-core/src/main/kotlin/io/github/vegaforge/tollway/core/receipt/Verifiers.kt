package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.Base64Codec
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.time.Instant

/** What a verifier checks: canonical body bytes and the decoded signature. */
public class SignatureInput(
    public val message: ByteArray,
    public val signature: ByteArray,
    public val keyId: String,
    public val algorithm: String,
)

/** A verifier's answer; [reason] explains a refusal. */
public data class SignatureCheck(
    val valid: Boolean,
    val reason: String? = null,
) {
    public companion object {
        /** A passing check. */
        @JvmField
        public val VALID: SignatureCheck = SignatureCheck(true)

        internal const val NO_TRUSTED_KEY = "signature does not verify against any trusted key"
    }
}

/**
 * Checks a receipt signature against keys the caller trusts. Verification
 * never trusts a key named only by the receipt (`spec/receipt.md`).
 */
public fun interface ReceiptVerifier {
    /** Checks [input]. An implementation may throw; [Receipts.verify] reports that as a failure. */
    public fun check(input: SignatureInput): SignatureCheck
}

/** Trusts raw Ed25519 public keys (32 bytes) by key id. */
public class Ed25519Verifier(
    publicKeys: Map<String, ByteArray>,
) : ReceiptVerifier {
    private val keys = publicKeys.mapValues { it.value.copyOf() }

    override fun check(input: SignatureInput): SignatureCheck {
        if (ReceiptAlgorithms.canonical(input.algorithm) !=
            ReceiptAlgorithms.EDDSA
        ) {
            return SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        }
        val key = keys[input.keyId] ?: return SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        return if (ReceiptAlgorithms.ed25519Verify(key, input.signature, input.message)) {
            SignatureCheck.VALID
        } else {
            SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        }
    }

    public companion object {
        /** Trusts base64url public keys; a key that does not decode is trusted for nothing. */
        @JvmStatic
        public fun fromBase64Url(publicKeys: Map<String, String>): Ed25519Verifier =
            Ed25519Verifier(publicKeys.mapValues { runCatching { Base64Codec.decodeUrl(it.value) }.getOrDefault(ByteArray(0)) })

        /** Trusts one signer's public key. */
        @JvmStatic
        public fun forSigner(signer: Ed25519Signer): Ed25519Verifier = Ed25519Verifier(mapOf(signer.keyId to signer.publicKey))
    }
}

/** Trusts P-256 public keys (`x`, `y` coordinates) by key id; refuses high-`s` signatures. */
public class EcdsaP256Verifier(
    keys: Map<String, Pair<ByteArray, ByteArray>>,
) : ReceiptVerifier {
    private val keys = keys.mapValues { (_, xy) -> xy.first.copyOf() to xy.second.copyOf() }

    override fun check(input: SignatureInput): SignatureCheck {
        if (input.algorithm != ReceiptAlgorithms.ES256) return SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        val (x, y) = keys[input.keyId] ?: return SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        return if (ReceiptAlgorithms.es256Verify(x, y, input.signature, input.message)) {
            SignatureCheck.VALID
        } else {
            SignatureCheck(false, SignatureCheck.NO_TRUSTED_KEY)
        }
    }

    public companion object {
        /** Trusts one signer's public key. */
        @JvmStatic
        public fun forSigner(signer: EcdsaP256Signer): EcdsaP256Verifier = EcdsaP256Verifier(mapOf(signer.keyId to (signer.x to signer.y)))
    }
}

/**
 * Verifies against a Tollway key-set document (`docs/receipt-format.md`,
 * `packages/core/src/receipt/key-set.ts`). The document is validated
 * strictly when constructed. A key's algorithm is bound to its entry, a
 * revoked key verifies nothing, and a retired key verifies only receipts
 * issued before its `retiredAt`.
 */
public class KeySetVerifier(
    document: JsonElement,
) : ReceiptVerifier {
    private sealed interface Status {
        data object Active : Status

        data class Retired(
            val at: Instant,
            val text: String,
        ) : Status

        data object Revoked : Status
    }

    private class Entry(
        val kid: String,
        val algorithm: String,
        val x: ByteArray,
        val y: ByteArray?,
        val status: Status,
    )

    private val entries: Map<String, Entry> = parse(document)

    private fun statusRefusal(
        entry: Entry,
        input: SignatureInput,
    ): SignatureCheck? {
        val status = entry.status as? Status.Retired
        return when {
            entry.status == Status.Revoked -> SignatureCheck(false, "key ${input.keyId} is revoked")
            status == null -> null
            else -> retiredRefusal(status, input)
        }
    }

    private fun retiredRefusal(
        status: Status.Retired,
        input: SignatureInput,
    ): SignatureCheck? {
        val issued =
            issuedAt(input.message)
                ?: return SignatureCheck(false, "key ${input.keyId} is retired and issuedAt is unreadable")
        if (issued.isBefore(status.at)) return null
        return SignatureCheck(false, "key ${input.keyId} was retired at ${status.text}, before this receipt was issued")
    }

    override fun check(input: SignatureInput): SignatureCheck {
        if (!ReceiptAlgorithms.isSupported(input.algorithm)) return SignatureCheck(false, "algorithm ${input.algorithm} is not supported")
        val entry = entries[input.keyId] ?: return SignatureCheck(false, "unknown key ${input.keyId}")
        if (ReceiptAlgorithms.canonical(entry.algorithm) != ReceiptAlgorithms.canonical(input.algorithm)) {
            return SignatureCheck(false, "key ${input.keyId} is bound to ${entry.algorithm}, not ${input.algorithm}")
        }
        statusRefusal(entry, input)?.let { return it }
        val ok =
            if (entry.y == null) {
                ReceiptAlgorithms.ed25519Verify(entry.x, input.signature, input.message)
            } else {
                ReceiptAlgorithms.es256Verify(entry.x, entry.y, input.signature, input.message)
            }
        return if (ok) SignatureCheck.VALID else SignatureCheck(false, "signature does not verify")
    }

    /** The key ids in this set. */
    public val keyIds: Set<String> get() = entries.keys

    private companion object {
        private val ENTRY_KEYS_OKP = setOf("kty", "crv", "x", "kid", "alg", "use", "status")
        private val ENTRY_KEYS_EC = ENTRY_KEYS_OKP + "y"

        fun invalid(detail: String): Nothing =
            throw TollwayException(TollwayErrorCode.INVALID_KEY_SET, "key-set document is invalid: $detail")

        fun parse(document: JsonElement): Map<String, Entry> {
            if (document !is JsonObject) invalid("(root): Expected object")
            (document.keys - setOf("keys", "issuedAt", "expiresAt")).firstOrNull()?.let { invalid("(root): Unrecognized key: \"$it\"") }
            for (key in listOf("issuedAt", "expiresAt")) {
                document[key]?.let { if (Timestamps.parse(text(it) ?: "") == null) invalid("$key: Invalid ISO datetime") }
            }
            val keys = document["keys"] as? JsonArray ?: invalid("keys: Expected array")
            val result = LinkedHashMap<String, Entry>()
            keys.forEachIndexed { index, element ->
                val entry = entry(element, "keys.$index")
                if (entry.kid in result) invalid("keys.$index.kid: duplicate kid ${entry.kid}")
                result[entry.kid] = entry
            }
            return result
        }

        @Suppress("CyclomaticComplexMethod")
        fun entry(
            element: JsonElement,
            path: String,
        ): Entry {
            if (element !is JsonObject) invalid("$path: Expected object")
            val kty = text(element["kty"])
            val allowed =
                when (kty) {
                    "OKP" -> ENTRY_KEYS_OKP
                    "EC" -> ENTRY_KEYS_EC
                    else -> invalid("$path.kty: Invalid discriminator value. Expected 'OKP' | 'EC'")
                }
            (element.keys - allowed).firstOrNull()?.let { invalid("$path: Unrecognized key: \"$it\"") }
            val kid = text(element["kid"])?.takeIf { it.isNotEmpty() } ?: invalid("$path.kid: expected a non-empty string")
            element["use"]?.let { if (text(it) != "sig") invalid("$path.use: Invalid literal value, expected \"sig\"") }
            val status = status(element["status"], "$path.status")
            return if (kty == "OKP") {
                if (text(element["crv"]) != "Ed25519") invalid("$path.crv: expected \"Ed25519\"")
                if (text(element["alg"]) != ReceiptAlgorithms.EDDSA) invalid("$path.alg: expected \"EdDSA\"")
                Entry(kid, ReceiptAlgorithms.EDDSA, coordinate(element["x"], ReceiptAlgorithms.ED25519_KEY_BYTES, "$path.x"), null, status)
            } else {
                if (text(element["crv"]) != "P-256") invalid("$path.crv: expected \"P-256\"")
                if (text(element["alg"]) != ReceiptAlgorithms.ES256) invalid("$path.alg: expected \"ES256\"")
                Entry(
                    kid,
                    ReceiptAlgorithms.ES256,
                    coordinate(element["x"], ReceiptAlgorithms.P256_SCALAR_BYTES, "$path.x"),
                    coordinate(element["y"], ReceiptAlgorithms.P256_SCALAR_BYTES, "$path.y"),
                    status,
                )
            }
        }

        @Suppress("CyclomaticComplexMethod") // One branch per key status rule, as in key-set.ts.
        fun status(
            element: JsonElement?,
            path: String,
        ): Status {
            if (element == null) return Status.Active
            if (element !is JsonObject) invalid("$path: Expected object")
            return when (text(element["state"])) {
                "active" -> {
                    if (element.keys != setOf("state")) invalid("$path: Unrecognized key")
                    Status.Active
                }

                "retired" -> {
                    if (element.keys != setOf("state", "retiredAt")) invalid("$path: retired needs exactly retiredAt")
                    val at = text(element["retiredAt"]) ?: invalid("$path.retiredAt: Required")
                    Status.Retired(Timestamps.parse(at) ?: invalid("$path.retiredAt: Invalid ISO datetime"), at)
                }

                "revoked" -> {
                    if (!setOf("state", "revokedAt").containsAll(element.keys)) invalid("$path: Unrecognized key")
                    element["revokedAt"]?.let {
                        if (Timestamps.parse(text(it) ?: "") ==
                            null
                        ) {
                            invalid("$path.revokedAt: Invalid ISO datetime")
                        }
                    }
                    Status.Revoked
                }

                else -> {
                    invalid("$path.state: Invalid discriminator value. Expected 'active' | 'retired' | 'revoked'")
                }
            }
        }

        fun coordinate(
            element: JsonElement?,
            bytes: Int,
            path: String,
        ): ByteArray {
            val value = text(element)?.takeIf { it.isNotEmpty() } ?: invalid("$path: expected base64url without padding")
            val decoded = runCatching { Base64Codec.decodeUrl(value) }.getOrNull() ?: invalid("$path: expected base64url without padding")
            if (decoded.size != bytes) invalid("$path: expected $bytes bytes")
            return decoded
        }

        fun text(element: JsonElement?): String? = (element as? JsonPrimitive)?.takeIf { it.isString }?.content

        fun issuedAt(message: ByteArray): Instant? {
            val body = runCatching { StrictJson.parse(String(message, Charsets.UTF_8)) }.getOrNull() as? JsonObject
            return text(body?.get("issuedAt"))?.let(Timestamps::parse)
        }
    }
}
