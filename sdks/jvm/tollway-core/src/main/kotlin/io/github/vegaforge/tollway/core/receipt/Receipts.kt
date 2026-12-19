package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.Base64Codec
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.CanonicalJson
import kotlinx.serialization.json.JsonElement
import java.time.Instant

/** Why a receipt failed verification. [ReceiptVerification.reason] adds the detail. */
public enum class ReceiptFailure {
    /** The receipt does not match the strict schema, including an unknown version or key. */
    MALFORMED,

    /** `signature.value` is not base64url. */
    SIGNATURE_ENCODING,

    /** The signature does not verify against any trusted key. */
    UNTRUSTED_SIGNATURE,

    /** The key set refused the key: unknown, wrong algorithm, revoked or retired. */
    KEY_REJECTED,

    /** The verifier itself threw. */
    VERIFIER_FAILED,

    /** A v2 receipt whose `expiresAt` is at or before `now`. */
    EXPIRED,
}

/**
 * The result of [Receipts.verify]. When [valid], [receipt] is the parsed,
 * verified value: use it, not the caller's input, which may carry fields the
 * signature never covered (ADR-2026-11-18-strict-receipt-verification).
 */
public data class ReceiptVerification(
    val valid: Boolean,
    val receipt: SignedReceipt? = null,
    val failure: ReceiptFailure? = null,
    val reason: String? = null,
)

/** Signing and strict verification of receipts (`spec/receipt.md`). */
public object Receipts {
    /**
     * Signs [body] over its RFC 8785 canonical bytes. Throws `signer-failed`
     * when the signer throws.
     */
    @JvmStatic
    public fun sign(
        body: ReceiptBody,
        signer: ReceiptSigner,
    ): SignedReceipt {
        @Suppress("TooGenericExceptionCaught") // A signer is caller code (an HSM, a KMS); any failure is signer-failed.
        val signature =
            try {
                signer.sign(CanonicalJson.canonicalBytes(body.toJson()))
            } catch (error: TollwayException) {
                throw error
            } catch (error: RuntimeException) {
                throw TollwayException(TollwayErrorCode.SIGNER_FAILED, "the receipt signer failed: ${error.message}", error)
            }
        return SignedReceipt(body, ReceiptSignature(signer.keyId, signer.algorithm, Base64Codec.encodeUrl(signature)))
    }

    /**
     * Verifies [candidate], typically the decoded `TOLLWAY-RECEIPT` header,
     * against [verifier] at [now]. Never throws: a malformed receipt, a bad
     * signature, a refused key, a failing verifier or an expired receipt is
     * an invalid result with a [ReceiptFailure] and a reason.
     */
    @JvmStatic
    @JvmOverloads
    public fun verify(
        candidate: JsonElement,
        verifier: ReceiptVerifier,
        now: Instant = Instant.now(),
    ): ReceiptVerification {
        val parsed =
            try {
                SignedReceipt.fromJson(candidate)
            } catch (error: TollwayException) {
                return invalid(ReceiptFailure.MALFORMED, error.message)
            }
        val signature =
            runCatching { Base64Codec.decodeUrl(parsed.signature.value) }.getOrNull()
                ?: return invalid(ReceiptFailure.SIGNATURE_ENCODING, "signature.value is not base64url")
        val refusal = checkSignature(parsed, signature, verifier) ?: checkExpiry(parsed, now)
        return refusal ?: ReceiptVerification(true, receipt = parsed)
    }

    private fun invalid(
        failure: ReceiptFailure,
        reason: String?,
    ) = ReceiptVerification(false, failure = failure, reason = reason)

    /** `null` when the signature verifies, else the refusal. */
    private fun checkSignature(
        parsed: SignedReceipt,
        signature: ByteArray,
        verifier: ReceiptVerifier,
    ): ReceiptVerification? {
        val input =
            SignatureInput(
                CanonicalJson.canonicalBytes(parsed.receipt.toJson()),
                signature,
                parsed.signature.keyId,
                parsed.signature.algorithm,
            )

        @Suppress("TooGenericExceptionCaught") // A verifier is caller code; any throw is a refusal, never a pass.
        val check =
            try {
                verifier.check(input)
            } catch (error: Exception) {
                return invalid(ReceiptFailure.VERIFIER_FAILED, "the verifier failed: ${error.message}")
            }
        if (check.valid) return null
        val reason = check.reason ?: SignatureCheck.NO_TRUSTED_KEY
        val failure =
            if (reason.startsWith(
                    "signature does not verify",
                )
            ) {
                ReceiptFailure.UNTRUSTED_SIGNATURE
            } else {
                ReceiptFailure.KEY_REJECTED
            }
        return invalid(failure, reason)
    }

    /** `null` unless a v2 receipt's `expiresAt` is at or before [now]. */
    private fun checkExpiry(
        parsed: SignedReceipt,
        now: Instant,
    ): ReceiptVerification? {
        val expiresAt = parsed.receipt.expiresAt?.let(Timestamps::parse) ?: return null
        return if (now.isBefore(expiresAt)) null else invalid(ReceiptFailure.EXPIRED, "receipt expired")
    }
}
