package io.github.vegaforge.tollway.core

import io.github.vegaforge.tollway.core.json.StrictJson
import io.github.vegaforge.tollway.core.receipt.EcdsaP256Signer
import io.github.vegaforge.tollway.core.receipt.EcdsaP256Verifier
import io.github.vegaforge.tollway.core.receipt.Ed25519Signer
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier
import io.github.vegaforge.tollway.core.receipt.KeySetVerifier
import io.github.vegaforge.tollway.core.receipt.ReceiptAlgorithms
import io.github.vegaforge.tollway.core.receipt.ReceiptBody
import io.github.vegaforge.tollway.core.receipt.ReceiptFailure
import io.github.vegaforge.tollway.core.receipt.ReceiptSigner
import io.github.vegaforge.tollway.core.receipt.Receipts
import io.github.vegaforge.tollway.core.receipt.SettlementReference
import io.github.vegaforge.tollway.core.receipt.SignedReceipt
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.math.BigInteger
import java.time.Instant

class ReceiptTest {
    // RFC 8032 section 7.1 TEST 2: published, insecure.
    private val signer = Ed25519Signer.fromSeed("TM0Imyj_ltqdtsNG7BFOD1uKMZ81q6Yk2oz27U-4pvs", "rfc8032-test2")

    // RFC 6979 appendix A.2.5 P-256 key: published, insecure.
    private val es256 =
        EcdsaP256Signer.fromJwk(
            "ya-p2EW6dRZrXCFXZ7HWk05Qw9s26JsSe4piKxIPZyE",
            "YP7UuiVanTHJYet0xjVtaMBJuJI7Yfps5mliLmDyn7Y",
            "eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk",
            "rfc6979-a25",
        )
    private val issued = Instant.parse("2026-12-18T00:00:00Z")
    private val now = Instant.parse("2026-12-18T12:00:00Z")

    private fun body(
        expiresAt: Instant? = Instant.parse("2026-12-19T00:00:00Z"),
        model: SettlementModel = SettlementModel.X402,
        settlement: SettlementReference = SettlementReference.Transaction("a".repeat(64)),
    ) = ReceiptBody.v2(
        "rcpt-1",
        "GPAYER",
        "GPAYEE",
        "10000000",
        "CASSET",
        "https://api.example.com/q",
        model,
        settlement,
        StellarNetwork.TESTNET,
        issued,
        "ozoBBvqbNXOJr_SLQJIJEjeBSNNBOyXN_rWlDtKm3rI",
        "GET",
        expiresAt,
    )

    private fun withExtra(
        signed: SignedReceipt,
        inBody: Boolean,
    ): JsonObject {
        val json = signed.toJson()
        return if (inBody) {
            JsonObject(json + ("receipt" to JsonObject(json["receipt"]!!.jsonObject + ("refunded" to JsonPrimitive("true")))))
        } else {
            JsonObject(json + ("note" to JsonPrimitive("paid in full")))
        }
    }

    @Test
    fun `an Ed25519 receipt round-trips and verification returns the parsed value`() {
        val signed = Receipts.sign(body(), signer)
        val result = Receipts.verify(signed.toJson(), Ed25519Verifier.forSigner(signer), now)
        assertTrue(result.valid, result.reason)
        assertEquals(signed, result.receipt)
        assertEquals(BigInteger.valueOf(10_000_000), result.receipt!!.receipt.amountValue)
    }

    @Test
    fun `fields the signature never covered make the receipt invalid`() {
        val signed = Receipts.sign(body(), signer)
        for (inBody in listOf(true, false)) {
            val result = Receipts.verify(withExtra(signed, inBody), Ed25519Verifier.forSigner(signer), now)
            assertFalse(result.valid)
            assertEquals(ReceiptFailure.MALFORMED, result.failure)
            assertTrue(result.reason!!.contains("Unrecognized key"), result.reason)
        }
    }

    @Test
    fun `an expired receipt is refused at and after expiresAt`() {
        val signed = Receipts.sign(body(), signer)
        val verifier = Ed25519Verifier.forSigner(signer)
        assertTrue(Receipts.verify(signed.toJson(), verifier, Instant.parse("2026-12-18T23:59:59.999Z")).valid)
        val expired = Receipts.verify(signed.toJson(), verifier, Instant.parse("2026-12-19T00:00:00Z"))
        assertEquals(ReceiptFailure.EXPIRED, expired.failure)
    }

    @Test
    fun `ES256 signs low-s and a high-s twin of the same signature is refused`() {
        val signed = Receipts.sign(body(), es256)
        val verifier = EcdsaP256Verifier.forSigner(es256)
        assertTrue(Receipts.verify(signed.toJson(), verifier, now).valid)
        val raw = Base64Codec.decodeUrl(signed.signature.value)
        val s = BigInteger(1, raw.copyOfRange(32, 64))
        val highS = raw.copyOfRange(0, 32) + ReceiptAlgorithms.scalar(ReceiptAlgorithms.P256_N - s)
        assertArrayEquals(raw, ReceiptAlgorithms.normaliseLowS(highS))
        val tampered = signed.copy(signature = signed.signature.copy(value = Base64Codec.encodeUrl(highS)))
        val result = Receipts.verify(tampered.toJson(), verifier, now)
        assertEquals(ReceiptFailure.UNTRUSTED_SIGNATURE, result.failure)
    }

    @Test
    fun `a verifier that throws is a failure, not a pass`() {
        val signed = Receipts.sign(body(), signer)
        val result = Receipts.verify(signed.toJson(), { error("boom") }, now)
        assertEquals(ReceiptFailure.VERIFIER_FAILED, result.failure)
    }

    @Test
    fun `a failing signer is reported as signer-failed`() {
        val broken =
            object : ReceiptSigner {
                override val keyId = "k"
                override val algorithm = "Ed25519"

                override fun sign(message: ByteArray): ByteArray = error("hsm offline")
            }
        assertEquals(TollwayErrorCode.SIGNER_FAILED, assertThrowsWith<TollwayException> { Receipts.sign(body(), broken) }.code)
    }

    @Test
    fun `body builders enforce the schema`() {
        val error =
            assertThrowsWith<TollwayException> {
                body(settlement = SettlementReference.ChannelCommitment("CCHAN", 1))
            }
        assertEquals(TollwayErrorCode.INVALID_RECEIPT, error.code)
        assertThrowsWith<TollwayException> { body(expiresAt = issued) }
        val channel = body(model = SettlementModel.MPP_CHANNEL, settlement = SettlementReference.ChannelCommitment("CCHAN", 3))
        assertEquals(3L, (channel.settlement as SettlementReference.ChannelCommitment).sequence)
    }

    @Test
    fun `key sets bind algorithms and honour retired and revoked keys`() {
        fun set(status: String?) =
            KeySetVerifier(
                StrictJson.parse(
                    """{"keys":[{"kty":"OKP","crv":"Ed25519","x":"${Base64Codec.encodeUrl(signer.publicKey)}",
                    "kid":"rfc8032-test2","alg":"EdDSA"${status?.let { ""","status":$it""" } ?: ""}}]}""",
                ),
            )
        val signed = Receipts.sign(body(), signer)
        assertTrue(Receipts.verify(signed.toJson(), set(null), now).valid)
        val revoked = Receipts.verify(signed.toJson(), set("""{"state":"revoked"}"""), now)
        assertEquals(ReceiptFailure.KEY_REJECTED, revoked.failure)
        assertTrue(Receipts.verify(signed.toJson(), set("""{"state":"retired","retiredAt":"2026-12-18T00:00:01Z"}"""), now).valid)
        val retired = Receipts.verify(signed.toJson(), set("""{"state":"retired","retiredAt":"2026-12-18T00:00:00Z"}"""), now)
        assertEquals(ReceiptFailure.KEY_REJECTED, retired.failure)
        val es = Receipts.sign(body(), es256)
        assertEquals(ReceiptFailure.KEY_REJECTED, Receipts.verify(es.toJson(), set(null), now).failure)
    }

    @Test
    fun `malformed key sets are refused when constructed`() {
        val good = """{"kty":"OKP","crv":"Ed25519","x":"${Base64Codec.encodeUrl(signer.publicKey)}","kid":"a","alg":"EdDSA"}"""
        for (document in listOf(
            """{"keys":[$good,$good]}""",
            """{"keys":[{"kty":"OKP","crv":"Ed25519","x":"AAAA","kid":"a","alg":"EdDSA"}]}""",
            """{"keys":[{"kty":"OKP","crv":"Ed25519","x":"${Base64Codec.encodeUrl(signer.publicKey)}","kid":"a","alg":"ES256"}]}""",
            """{"keys":[],"extra":1}""",
            """{"keys":[{"kty":"RSA"}]}""",
        )) {
            assertEquals(
                TollwayErrorCode.INVALID_KEY_SET,
                assertThrowsWith<TollwayException> { KeySetVerifier(StrictJson.parse(document)) }.code,
            )
        }
    }

    @Test
    fun `an untrusted key id never verifies`() {
        val signed = Receipts.sign(body(), signer)
        val other = Ed25519Verifier(mapOf("someone-else" to signer.publicKey))
        assertEquals(ReceiptFailure.UNTRUSTED_SIGNATURE, Receipts.verify(signed.toJson(), other, now).failure)
    }
}
