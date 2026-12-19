package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Headers
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import io.github.vegaforge.tollway.testsupport.get
import io.github.vegaforge.tollway.testsupport.str
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import mockwebserver3.MockWebServer
import okhttp3.OkHttpClient
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.stellar.sdk.KeyPair

/**
 * The x402 `exact` payload the JVM builds must be byte-identical to the one
 * `createX402Settler` built from the same challenge, key, clock and network
 * answers (scripts/generate-client-vectors.mjs).
 */
class X402PayloadVectorTest {
    private val vector = ClientVectors.x402
    private val stellar = FakeStellar(vector)
    private val server = MockWebServer()

    @BeforeEach
    fun start() {
        server.dispatcher = stellar.dispatcher()
        server.start()
    }

    @AfterEach
    fun stop() {
        server.close()
    }

    private fun scheme(signer: X402Signer = KeypairX402Signer.fromSecretSeed(vector["payerSeed"].str())) =
        ExactStellarScheme(
            signer,
            StellarNetwork.TESTNET,
            StellarEndpoints(server.url("/rpc").toString(), server.url("/").toString()),
            OkHttpClient(),
            stellar.clock,
        )

    private fun paymentRequired(): JsonObject = Headers.decodeX402(vector["paymentRequired"].str()) as JsonObject

    @Test
    fun `the signed payment header equals the TypeScript client's byte for byte`() {
        val required = paymentRequired()
        val requirements = (required["accepts"] as JsonArray)[0] as JsonObject

        val payload = scheme().paymentPayload(required, requirements)

        assertEquals(Headers.decodeX402(vector["paymentSignature"].str()), payload)
        assertEquals(vector["paymentSignature"].str(), Headers.encodeX402(payload))
        assertEquals((vector["rpcCalls"] as JsonArray).map { it.str() }, stellar.rpcCalls)
    }

    @Test
    fun `the signer's address must be the only unsigned authorization`() {
        val required = paymentRequired()
        val requirements = (required["accepts"] as JsonArray)[0] as JsonObject
        val other = KeypairX402Signer.fromSecretSeed(KeyPair.fromSecretSeed(ByteArray(32) { 7 }).secretSeed)

        val thrown = assertThrowsWith<TollwayException> { scheme(other).paymentPayload(required, requirements) }

        assertEquals(TollwayErrorCode.PAYMENT_FAILED, thrown.code)
        assertTrue(thrown.message!!.startsWith("Expected to sign with [${other.address}], but got [${vector["payer"].str()}]"))
    }

    @Test
    fun `fees must be sponsored`() {
        val required = paymentRequired()
        val unsponsored =
            JsonObject(
                ((required["accepts"] as JsonArray)[0] as JsonObject) +
                    ("extra" to JsonObject(mapOf("areFeesSponsored" to JsonPrimitive(false)))),
            )

        val thrown = assertThrowsWith<TollwayException> { scheme().paymentPayload(required, unsponsored) }

        assertEquals("Exact scheme requires areFeesSponsored to be true", thrown.message)
        assertTrue(stellar.rpcCalls.isEmpty(), "nothing reaches the network before the terms are checked")
    }

    @Test
    fun `the key never appears in the signer's string form`() {
        val signer = KeypairX402Signer.fromSecretSeed(vector["payerSeed"].str())
        assertEquals("KeypairX402Signer(address=${vector["payer"].str()})", signer.toString())
    }
}
