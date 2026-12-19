package io.github.vegaforge.tollway.core

import io.github.vegaforge.tollway.core.json.CanonicalJson
import io.github.vegaforge.tollway.core.json.StrictJson
import io.github.vegaforge.tollway.core.receipt.EcdsaP256Verifier
import io.github.vegaforge.tollway.core.receipt.Ed25519Signer
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier
import io.github.vegaforge.tollway.core.receipt.ReceiptAlgorithms
import io.github.vegaforge.tollway.core.receipt.ReceiptFailure
import io.github.vegaforge.tollway.core.receipt.ReceiptVerifier
import io.github.vegaforge.tollway.core.receipt.Receipts
import io.github.vegaforge.tollway.core.receipt.SignatureInput
import io.github.vegaforge.tollway.testsupport.Vectors
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import io.github.vegaforge.tollway.testsupport.get
import io.github.vegaforge.tollway.testsupport.str
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.DynamicTest.dynamicTest
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.TestFactory
import java.time.Instant

/** Every case in spec/vectors for canonical JSON, numbers, headers, offers and receipts. */
class ConformanceVectorsTest {
    private val canonical = Vectors.load("canonical-and-ed25519.json")

    private fun hex(bytes: ByteArray) = bytes.joinToString("") { "%02x".format(it) }

    @TestFactory
    fun `canonical JSON and Ed25519 signatures`(): List<DynamicTest> {
        val key = canonical["schema"]["signingTestKey"]
        val signer = Ed25519Signer.fromSeed(key["private"].str())
        assertEquals(key["public"].str(), Base64Codec.encodeUrl(signer.publicKey))
        return (canonical["vectors"] as JsonArray).map { vector ->
            dynamicTest(vector["name"].str()) {
                val text = CanonicalJson.canonicalize(vector["input"]!!)
                assertEquals(vector["canonicalJson"].str(), text)
                assertEquals(vector["canonicalHex"].str(), hex(text.toByteArray(Charsets.UTF_8)))
                // Ed25519 is deterministic, so the published signature is reproduced exactly.
                assertEquals(vector["signatureBase64url"].str(), Base64Codec.encodeUrl(signer.sign(text.toByteArray(Charsets.UTF_8))))
            }
        }
    }

    @TestFactory
    fun `published ES256 signatures verify, and are low-s`(): List<DynamicTest> {
        val key = canonical["schema"]["es256TestKey"]
        val verifier =
            EcdsaP256Verifier(mapOf(key["kid"].str() to (Base64Codec.decodeUrl(key["x"].str()) to Base64Codec.decodeUrl(key["y"].str()))))
        return (canonical["es256Vectors"] as JsonArray).map { vector ->
            dynamicTest(vector["name"].str()) {
                val message = CanonicalJson.canonicalBytes(vector["input"]!!)
                assertEquals(vector["canonicalHex"].str(), hex(message))
                val signature = Base64Codec.decodeUrl(vector["signatureBase64url"].str())
                assertArrayEquals(signature, ReceiptAlgorithms.normaliseLowS(signature))
                assertTrue(verifier.check(SignatureInput(message, signature, key["kid"].str(), "ES256")).valid)
            }
        }
    }

    @TestFactory
    fun `numbers serialize as ECMAScript Number toString`(): List<DynamicTest> =
        Vectors.cases("numbers.json").map { vector ->
            val bits = java.lang.Long.parseUnsignedLong(vector["bits"].str(), 16)
            val expected = vector["serialization"].str()
            dynamicTest("${vector["bits"].str()} -> $expected") {
                val value = java.lang.Double.longBitsToDouble(bits)
                // Through the canonicalizer, from the exact decimal value of the double.
                val literal = if (value == 0.0) "0" else BigDecimalText.of(value)
                assertEquals(expected, CanonicalJson.canonicalize(StrictJson.parse(literal)))
            }
        }

    @TestFactory
    fun `offer hashes`(): List<DynamicTest> =
        Vectors.cases("offers.json").map { vector ->
            dynamicTest(vector["name"].str()) {
                val input = vector["input"]!!.jsonObject
                assertEquals(vector["expected"]["offerHash"].str(), OfferHash.hash(input))
                assertEquals(vector["expected"]["offerHash"].str(), PaymentOffer.fromJson(input).hash())
            }
        }

    @TestFactory
    fun `header codecs`(): List<DynamicTest> =
        Vectors.cases("headers.json").map { vector ->
            dynamicTest(vector["name"].str()) { headerCase(vector) }
        }

    private fun headerMap(json: JsonElement?): Map<String, List<String>> =
        json!!.jsonObject.mapValues { (_, value) ->
            if (value is JsonArray) value.map { it.str() } else listOf(value.str())
        }

    private fun headerCase(vector: JsonObject) {
        val name = vector["name"].str()
        val input = vector["input"]
        val expected = vector["expected"]
        val tollway = name.startsWith("tollway-")
        val decode: (String) -> JsonElement = if (tollway) Headers::decodeTollway else Headers::decodeX402
        val encode: (JsonElement) -> String = if (tollway) Headers::encodeTollway else Headers::encodeX402
        when {
            name.startsWith("mpp-authorization") -> {
                assertEquals(
                    (expected["value"] as? JsonPrimitive)?.takeIf { it.isString }?.content,
                    Headers.readMppCredential(headerMap(input["headers"])),
                )
            }

            name == "header-lookup-is-case-insensitive" -> {
                assertEquals(expected["value"].str(), Headers.read(headerMap(input["headers"]), input["name"].str()))
            }

            expected["throws"] != null -> {
                val error = assertThrowsWith<TollwayException> { decode(input["value"].str()) }
                assertEquals(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, error.code)
            }

            expected["header"] != null -> {
                // The vector stores `value` with sorted keys while the header keeps the
                // sender's order, so the encoder is checked by round trip and the
                // published header by decoding.
                assertEquals(input["value"], decode(encode(input["value"]!!)))
                assertEquals(expected["decoded"], decode(expected["header"].str()))
            }

            else -> {
                assertEquals(expected["decoded"], decode(input["value"].str()))
            }
        }
    }

    @TestFactory
    fun `receipt verification`(): List<DynamicTest> =
        Vectors.cases("receipts.json").map { vector ->
            dynamicTest(vector["name"].str()) { receiptCase(vector) }
        }

    private fun verifierFor(keys: JsonObject): ReceiptVerifier =
        if (keys["kty"] != null) {
            EcdsaP256Verifier(
                mapOf(keys["kid"].str() to (Base64Codec.decodeUrl(keys["x"].str()) to Base64Codec.decodeUrl(keys["y"].str()))),
            )
        } else {
            Ed25519Verifier.fromBase64Url(keys.mapValues { it.value.str() })
        }

    private fun receiptCase(vector: JsonObject) {
        val input = vector["input"]!!.jsonObject
        val expected = vector["expected"]!!.jsonObject
        val signed =
            input["signed"] ?: JsonObject(mapOf("receipt" to input["body"]!!, "signature" to input["signature"]!!))
        val now = input["now"]?.let { Instant.parse(it.str()) } ?: Instant.parse("2026-12-18T12:00:00.000Z")
        val result = Receipts.verify(signed, verifierFor(input["keys"]!!.jsonObject), now)
        val valid = (expected["valid"] as JsonPrimitive).content == "true"
        assertEquals(valid, result.valid, vector["why"].str())
        if (valid) {
            assertEquals(expected["receipt"], result.receipt!!.receipt.toJson())
            return
        }
        val reason = expected["reason"].str()
        val failure =
            when {
                reason.startsWith("signature does not verify") -> ReceiptFailure.UNTRUSTED_SIGNATURE
                reason == "signature.value is not base64url" -> ReceiptFailure.SIGNATURE_ENCODING
                else -> ReceiptFailure.MALFORMED
            }
        assertEquals(failure, result.failure)
        assertEquals(reason, result.reason)
    }

    @Test
    fun `error codes match spec errors json exactly`() {
        val spec =
            Vectors
                .repoRoot()
                .resolve("spec/errors.json")
                .toFile()
                .readText()
        val codes = StrictJson.parse(spec)["codes"]!!.jsonArray.map { it.str() }
        assertEquals(codes, TollwayErrorCode.entries.map { it.wire })
        assertFalse(codes.isEmpty())
    }
}

/** The exact decimal expansion of a double, as a JSON literal that reads back to the same double. */
private object BigDecimalText {
    fun of(value: Double): String =
        java.math
            .BigDecimal(value)
            .toString()
            .replace("E", "e")
}
