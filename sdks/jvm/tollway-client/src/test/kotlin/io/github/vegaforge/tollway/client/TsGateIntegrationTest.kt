package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.policy.Policy
import io.github.vegaforge.tollway.core.policy.PolicyEngine
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier
import io.github.vegaforge.tollway.testsupport.Vectors
import io.github.vegaforge.tollway.testsupport.get
import io.github.vegaforge.tollway.testsupport.str
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.condition.EnabledIfEnvironmentVariable
import java.math.BigInteger
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit

/**
 * The JVM client paying a real TypeScript gate (createPaywall behind
 * expressPaywall) that settles through the mock facilitator. The harness is
 * sdks/jvm/scripts/integration-gate.mjs. Opt in with
 * `TOLLWAY_JVM_INTEGRATION=1` after `pnpm install` and building the core,
 * server and adapter-express packages.
 */
@EnabledIfEnvironmentVariable(named = "TOLLWAY_JVM_INTEGRATION", matches = "1")
class TsGateIntegrationTest {
    private lateinit var harness: Process
    private lateinit var endpoints: JsonObject
    private val http = OkHttpClient()

    @BeforeEach
    fun start() {
        val script = Vectors.repoRoot().resolve("sdks/jvm/scripts/integration-gate.mjs")
        harness =
            ProcessBuilder("node", script.toString())
                .redirectError(ProcessBuilder.Redirect.INHERIT)
                .start()
        val line = harness.inputStream.bufferedReader().readLine() ?: error("the integration gate exited before it was ready")
        endpoints = Json.parseToJsonElement(line) as JsonObject
    }

    @AfterEach
    fun stop() {
        harness.outputStream.close()
        if (!harness.waitFor(SHUTDOWN_SECONDS, TimeUnit.SECONDS)) harness.destroyForcibly()
    }

    @Test
    fun `pays the TypeScript gate through the mock facilitator and commits only the verified receipt`() {
        val engine = PolicyEngine(Policy.parse("""{"policyVersion":1,"budgets":{"daily":"25000"}}"""))
        val signer = KeypairX402Signer.fromSecretSeed(endpoints["payerSeed"].str())
        val paid = CopyOnWriteArrayList<PaidResult<*>>()
        val payer =
            TollwayPayer
                .builder()
                .network(StellarNetwork.TESTNET)
                .signer(signer)
                .policy(engine)
                .verifier(Ed25519Verifier.fromBase64Url(mapOf(endpoints["receiptKeyId"].str() to endpoints["receiptPublicKey"].str())))
                .endpoints(StellarEndpoints(endpoints["rpcUrl"].str(), endpoints["horizonUrl"].str()))
                .build()
        val client = OkHttpClient.Builder().addInterceptor(TollwayInterceptor(payer) { paid += it }).build()

        val body =
            client.newCall(Request.Builder().url(endpoints["gateUrl"].str()).build()).execute().use { response ->
                assertEquals(200, response.code)
                response.body.string()
            }

        assertEquals("quote", body)
        val receipt = paid.single().receipt.receipt
        assertEquals(signer.address, receipt.payer)
        assertEquals("10000", receipt.amount)
        val offer = paid.single().offer
        assertEquals(BigInteger.valueOf(15_000), engine.headroom(offer.asset, offer.payTo).headroom)

        val calls = facilitatorCalls()
        assertEquals(listOf("/verify", "/settle"), calls.map { it["path"].str() }.filter { it != "/supported" })
    }

    private fun facilitatorCalls(): List<JsonObject> =
        http.newCall(Request.Builder().url("${endpoints["facilitatorUrl"].str()}/_calls").build()).execute().use { response ->
            ((Json.parseToJsonElement(response.body.string()) as JsonObject)["calls"] as JsonArray).map { it as JsonObject }
        }

    private companion object {
        const val SHUTDOWN_SECONDS = 10L
    }
}
