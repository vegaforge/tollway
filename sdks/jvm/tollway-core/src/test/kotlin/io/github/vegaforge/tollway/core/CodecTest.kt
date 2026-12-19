package io.github.vegaforge.tollway.core

import io.github.vegaforge.tollway.core.json.CanonicalJson
import io.github.vegaforge.tollway.core.json.StrictJson
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.math.BigInteger

class CodecTest {
    @Test
    fun `amounts are integer strings held as BigInteger`() {
        assertEquals(BigInteger("340282366920938463463374607431768211456"), Amounts.parse("340282366920938463463374607431768211456"))
        assertEquals(BigInteger.ZERO, Amounts.parse("000"))
        for (bad in listOf("", "-1", "+1", "1.0", "1e3", " 1", "1 ", "١")) {
            assertEquals(TollwayErrorCode.INVALID_AMOUNT, assertThrowsWith<TollwayException> { Amounts.parse(bad) }.code, bad)
        }
        assertEquals(TollwayErrorCode.INVALID_AMOUNT, assertThrowsWith<TollwayException> { Amounts.format(BigInteger.ONE.negate()) }.code)
    }

    @Test
    fun `canonicalization refuses lone surrogates with their path`() {
        val lone = JsonObject(mapOf("a" to JsonArray(listOf(JsonPrimitive("x\uD800")))))
        val error = assertThrowsWith<TollwayException> { CanonicalJson.canonicalize(lone) }
        assertEquals(TollwayErrorCode.CANONICALIZATION_FAILED, error.code)
        assertEquals("lone high surrogate in string at $.a[0]", error.message)
        val key = JsonObject(mapOf("\uDC00" to JsonPrimitive(1)))
        assertEquals(
            "lone low surrogate in object key at $.\uDC00",
            assertThrowsWith<TollwayException> { CanonicalJson.canonicalize(key) }.message,
        )
    }

    @Test
    fun `canonical form sorts keys, keeps escaping minimal and formats numbers`() {
        val value = StrictJson.parse("""{"b":[1.0,2.50,-0,1e21,1e-7],"a":"\u0001\"\\é","A":true}""")
        assertEquals("""{"A":true,"a":"\u0001\"\\é","b":[1,2.5,0,1e+21,1e-7]}""", CanonicalJson.canonicalize(value))
        assertEquals("""{"b":[1,2.5,0,1e+21,1e-7],"a":"\u0001\"\\é","A":true}""", CanonicalJson.stringify(value))
    }

    @Test
    fun `strict JSON refuses what a lenient parser would accept`() {
        for (text in listOf("""{"a":1,}""", "[1,]", "01", "1.", "+1", "NaN", """{"a":1} x""", "\"\t\"", """{'a':1}""", "")) {
            assertThrowsWith<TollwayException> { StrictJson.parse(text) }
        }
        assertEquals(JsonPrimitive(1), StrictJson.parse(" 1 "))
    }

    @Test
    fun `base64 decoders keep their alphabets apart`() {
        assertEquals(
            TollwayErrorCode.INVALID_SIGNATURE_ENCODING,
            assertThrowsWith<TollwayException> {
                Base64Codec.decodeStandard("AAAA-w==")
            }.code,
        )
        assertThrowsWith<TollwayException> { Base64Codec.decodeUrl("AAAA+w") }
        assertThrowsWith<TollwayException> { Base64Codec.decodeUrl("AAA=") }
        assertArrayEquals(Base64Codec.decodeEither("-_8"), Base64Codec.decodeEither("+/8="))
        assertArrayEquals(byteArrayOf(-5, -1), Base64Codec.decodeEither("+/8="))
    }

    @Test
    fun `x402 headers refuse non-JSON payloads and Tollway headers accept padding`() {
        val notJson = Base64Codec.encodeStandard("not-json".toByteArray())
        assertEquals(TollwayErrorCode.INVALID_SIGNATURE_ENCODING, assertThrowsWith<TollwayException> { Headers.decodeX402(notJson) }.code)
        val value = JsonObject(mapOf("resource" to JsonPrimitive("https://example.test/q")))
        val encoded = Headers.encodeTollway(value)
        assertEquals(value, Headers.decodeTollway(encoded + "=".repeat((4 - encoded.length % 4) % 4)))
    }

    @Test
    fun `header lookup is case-insensitive and empty values are absent`() {
        val headers = mapOf("payment-signature" to listOf("first", "second"), "X-Empty" to emptyList())
        assertEquals("first", Headers.read(headers, "PAYMENT-SIGNATURE"))
        assertNull(Headers.read(headers, "x-empty"))
        assertNull(Headers.readMppCredential(mapOf("Authorization" to listOf("Payment"))))
    }

    @Test
    fun `offers parse strictly`() {
        val good = """{"resource":"r","amount":"1","asset":"C","payTo":"G","network":"testnet","models":["x402","mpp-charge"]}"""
        val offer = PaymentOffer.fromJson(StrictJson.parse(good))
        assertEquals(listOf(SettlementModel.X402, SettlementModel.MPP_CHARGE), offer.models)
        assertEquals(StrictJson.parse(good), offer.toJson())
        for (bad in listOf(
            good.replace("\"1\"", "\"1.5\""),
            good.replace("testnet", "futurenet"),
            good.replace("\"x402\",", "\"lightning\","),
            good.replace("}", ",\"extra\":1}"),
            good.replace("[\"x402\",\"mpp-charge\"]", "[]"),
        )) {
            assertEquals(
                TollwayErrorCode.OFFER_REJECTED,
                assertThrowsWith<TollwayException> { PaymentOffer.fromJson(StrictJson.parse(bad)) }.code,
                bad,
            )
        }
        assertTrue(offer.hash().isNotEmpty())
    }
}
