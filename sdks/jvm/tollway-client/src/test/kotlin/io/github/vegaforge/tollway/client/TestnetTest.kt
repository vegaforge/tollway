package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.condition.EnabledIfEnvironmentVariable
import org.stellar.sdk.Address
import org.stellar.sdk.Asset
import org.stellar.sdk.Auth
import org.stellar.sdk.KeyPair
import org.stellar.sdk.Network
import org.stellar.sdk.Transaction
import org.stellar.sdk.operations.InvokeHostFunctionOperation
import org.stellar.sdk.xdr.SCValType
import java.time.Clock
import java.time.Duration

/**
 * Against Stellar testnet. Opt in with `TOLLWAY_JVM_TESTNET=1`; it reaches
 * friendbot, the public Soroban RPC and Horizon.
 *
 * - The exact-scheme test funds two fresh accounts with friendbot and signs a
 *   real fee-sponsored transfer of native XLM through its Stellar Asset
 *   Contract, which the public RPC must simulate cleanly twice.
 * - The end-to-end test also needs `TOLLWAY_TESTNET_URL`, a resource behind
 *   a Tollway gate settling on testnet, `TOLLWAY_TESTNET_PAYER_SEED`, a funded
 *   payer, and optionally `TOLLWAY_TESTNET_RECEIPT_KEYS`, a JSON object of
 *   receipt key id to base64url Ed25519 public key.
 */
@EnabledIfEnvironmentVariable(named = "TOLLWAY_JVM_TESTNET", matches = "1")
class TestnetTest {
    private val http = OkHttpClient.Builder().callTimeout(Duration.ofSeconds(CALL_TIMEOUT_SECONDS)).build()

    private fun funded(): KeyPair {
        val keyPair = KeyPair.random()
        http.newCall(Request.Builder().url("https://friendbot.stellar.org/?addr=${keyPair.accountId}").build()).execute().use {
            assertEquals(200, it.code, "friendbot funds ${keyPair.accountId}")
        }
        return keyPair
    }

    @Test
    fun `the exact scheme signs a transfer the public testnet RPC simulates`() {
        val payer = funded()
        val payee = funded()
        val asset = Asset.createNativeAsset().getContractId(Network.TESTNET)
        val requirements =
            JsonObject(
                mapOf(
                    "scheme" to JsonPrimitive("exact"),
                    "network" to JsonPrimitive("stellar:testnet"),
                    "asset" to JsonPrimitive(asset),
                    "amount" to JsonPrimitive("100"),
                    "payTo" to JsonPrimitive(payee.accountId),
                    "maxTimeoutSeconds" to JsonPrimitive(60),
                    "extra" to JsonObject(mapOf("areFeesSponsored" to JsonPrimitive(true))),
                ),
            )
        val required =
            JsonObject(
                mapOf(
                    "x402Version" to JsonPrimitive(2),
                    "accepts" to kotlinx.serialization.json.JsonArray(listOf(requirements)),
                ),
            )
        val signer = KeypairX402Signer.fromSecretSeed(payer.secretSeed)
        val scheme = ExactStellarScheme(signer, StellarNetwork.TESTNET, StellarEndpoints(), http, Clock.systemUTC())

        val payload = scheme.paymentPayload(required, requirements)

        val xdr = ((payload["payload"] as JsonObject)["transaction"] as JsonPrimitive).content
        val transaction = Transaction.fromEnvelopeXdr(xdr, Network.TESTNET) as Transaction
        val operation = transaction.operations.single() as InvokeHostFunctionOperation
        val auth = operation.auth.single()
        val credentials = requireNotNull(Auth.getAddressCredentials(auth.credentials)) { "the transfer is authorized by an address" }
        assertEquals(payer.accountId, Address.fromSCAddress(credentials.address).toString())
        assertNotEquals(SCValType.SCV_VOID, credentials.signature.discriminant, "the payer's entry is signed")
        assertEquals(0, transaction.signatures.size, "the facilitator signs and pays the fee, never the client")
    }

    @Test
    fun `pays a live testnet gate end to end`() {
        val url = System.getenv("TOLLWAY_TESTNET_URL")
        val seed = System.getenv("TOLLWAY_TESTNET_PAYER_SEED")
        assumeTrue(!url.isNullOrBlank() && !seed.isNullOrBlank(), "set TOLLWAY_TESTNET_URL and TOLLWAY_TESTNET_PAYER_SEED")
        val keys =
            System.getenv("TOLLWAY_TESTNET_RECEIPT_KEYS")?.let { raw ->
                (Json.parseToJsonElement(raw) as JsonObject).mapValues { (it.value as JsonPrimitive).content }
            }
        val paid = java.util.concurrent.CopyOnWriteArrayList<PaidResult<*>>()
        val payer =
            TollwayPayer
                .builder()
                .network(StellarNetwork.TESTNET)
                .signer(KeypairX402Signer.fromSecretSeed(seed.toCharArray()))
                .verifier(keys?.let { Ed25519Verifier.fromBase64Url(it) })
                .build()
        val client = OkHttpClient.Builder().addInterceptor(TollwayInterceptor(payer) { paid += it }).build()

        client.newCall(Request.Builder().url(url).build()).execute().use { assertEquals(200, it.code) }

        assertEquals(
            StellarNetwork.TESTNET,
            paid
                .single()
                .receipt.receipt.network,
        )
    }

    private companion object {
        const val CALL_TIMEOUT_SECONDS = 60L
    }
}
