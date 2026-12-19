package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.Headers
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.policy.Policy
import io.github.vegaforge.tollway.core.policy.PolicyEngine
import io.github.vegaforge.tollway.core.receipt.Ed25519Signer
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier
import io.github.vegaforge.tollway.core.receipt.ReceiptBody
import io.github.vegaforge.tollway.core.receipt.Receipts
import io.github.vegaforge.tollway.core.receipt.SettlementReference
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import io.github.vegaforge.tollway.testsupport.str
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertInstanceOf
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import java.math.BigInteger
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpResponse
import java.util.concurrent.ConcurrentLinkedDeque
import java.util.concurrent.CopyOnWriteArrayList

/**
 * The paying client end to end against a scripted gate: policy hold before
 * signing, the signed header, receipt verification and binding before the
 * hold is committed, and each settlement outcome.
 */
class TollwayPayerTest {
    private val vector = ClientVectors.x402
    private val stellar = FakeStellar(vector)
    private val server = MockWebServer()
    private val issuer = Ed25519Signer.fromSeed(ByteArray(32) { 1 }, "gate-1")
    private val paidAnswers = ConcurrentLinkedDeque<(RecordedRequest) -> MockResponse>()
    private val signatures = CopyOnWriteArrayList<String>()
    private val sleeps = CopyOnWriteArrayList<Long>()
    private var unpaidRequests = 0

    private val resource get() = server.url("/quotes").toString()

    @BeforeEach
    fun start() {
        server.dispatcher = stellar.dispatcher(::gate)
        server.start()
    }

    @AfterEach
    fun stop() {
        server.close()
    }

    private fun gate(request: RecordedRequest): MockResponse {
        val signature = request.headers[Challenges.PAYMENT_SIGNATURE_HEADER]
        if (signature == null) {
            unpaidRequests += 1
            return MockResponse
                .Builder()
                .code(402)
                .setHeader(Challenges.PAYMENT_REQUIRED_HEADER, vector["paymentRequired"].str())
                .build()
        }
        signatures += signature
        return (paidAnswers.pollFirst() ?: { paid() })(request)
    }

    private fun paid(amount: String = "10000"): MockResponse {
        val body =
            ReceiptBody.v1(
                "receipt-1",
                vector["payer"].str(),
                PAYEE,
                amount,
                ASSET,
                resource,
                SettlementModel.X402,
                SettlementReference.Transaction("ab".repeat(32)),
                StellarNetwork.TESTNET,
                stellar.clock.instant(),
            )
        val receipt = Receipts.sign(body, issuer)
        return MockResponse
            .Builder()
            .code(200)
            .setHeader("TOLLWAY-RECEIPT", Headers.encodeTollway(receipt.toJson()))
            .body("quote")
            .build()
    }

    private fun engine(daily: String = "25000") =
        PolicyEngine(Policy.parse("""{"policyVersion":1,"budgets":{"daily":"$daily"}}"""), stellar.clock)

    private fun payer(
        engine: PolicyEngine?,
        configure: TollwayPayer.Builder.() -> Unit = {},
    ): TollwayPayer =
        TollwayPayer
            .builder()
            .network(StellarNetwork.TESTNET)
            .signer(KeypairX402Signer.fromSecretSeed(vector["payerSeed"].str()))
            .policy(engine)
            .verifier(Ed25519Verifier.forSigner(issuer))
            .clock(stellar.clock)
            .sleeper { sleeps += it }
            .endpoints(StellarEndpoints(server.url("/rpc").toString(), server.url("/").toString()))
            .apply(configure)
            .build()

    private fun okHttp(
        payer: TollwayPayer,
        listener: PaymentListener? = null,
    ): OkHttpClient = OkHttpClient.Builder().addInterceptor(TollwayInterceptor(payer, listener)).build()

    private fun fetch(payer: TollwayPayer): String =
        okHttp(payer).newCall(Request.Builder().url(resource).build()).execute().use { response ->
            assertEquals(200, response.code)
            response.body.string()
        }

    private fun refusal(payer: TollwayPayer): TollwayPaymentException = assertThrowsWith<TollwayPaymentException> { fetch(payer) }

    private fun headroom(engine: PolicyEngine): BigInteger? = engine.headroom(ASSET, PAYEE).headroom

    @Test
    fun `pays the challenge, verifies and binds the receipt, then commits the hold`() {
        val engine = engine()
        val paid = CopyOnWriteArrayList<PaidResult<*>>()
        val client = okHttp(payer(engine), { paid += it })

        val body = client.newCall(Request.Builder().url(resource).build()).execute().use { it.body.string() }

        assertEquals("quote", body)
        assertEquals(listOf(vector["paymentSignature"].str()), signatures, "the header is the TypeScript client's, byte for byte")
        assertEquals(BigInteger.valueOf(15_000), headroom(engine))
        assertEquals(
            resource,
            paid
                .single()
                .receipt.receipt.resource,
        )
        assertEquals("10000", paid.single().offer.amount)
    }

    @Test
    fun `a policy refusal stops the payment before anything is signed`() {
        val failure = refusal(payer(engine(daily = "5000"))).failure

        assertInstanceOf(PolicyBlockedException::class.java, failure)
        assertEquals(TollwayErrorCode.POLICY_BLOCKED, failure.code)
        assertTrue(signatures.isEmpty())
        assertTrue(stellar.rpcCalls.isEmpty(), "no simulation, no signature")
    }

    @Test
    fun `an offer over maxAmount is refused before routing or policy`() {
        val engine = engine()
        val checks = OfferChecks(maxAmount = mapOf(ASSET to BigInteger.valueOf(5_000)))

        val failure = refusal(payer(engine) { offerChecks(checks) }).failure

        assertEquals(TollwayErrorCode.OFFER_REJECTED, failure.code)
        assertEquals(BigInteger.valueOf(25_000), headroom(engine))
        assertTrue(stellar.rpcCalls.isEmpty())
    }

    @Test
    fun `a receipt for a different amount is refused and the hold is left for the caller`() {
        val engine = engine()
        paidAnswers += { paid(amount = "1") }

        val failure = refusal(payer(engine)).failure as UnconfirmedSettlementException

        assertEquals(TollwayErrorCode.RECEIPT_OFFER_MISMATCH, failure.code)
        assertEquals("amount", (failure.cause as ReceiptOfferMismatchException).field)
        assertEquals(BigInteger.valueOf(15_000), headroom(engine), "the hold still counts")
        // Neither committed nor released: releasing a committed hold would throw.
        engine.release(requireNotNull(failure.reservation))
        assertEquals(BigInteger.valueOf(25_000), headroom(engine))
    }

    @Test
    fun `a receipt signed by an untrusted key is refused`() {
        val stranger = Ed25519Signer.fromSeed(ByteArray(32) { 2 }, "gate-1")
        val failure = refusal(payer(engine()) { verifier(Ed25519Verifier.forSigner(stranger)) }).failure

        assertEquals(TollwayErrorCode.RECEIPT_VERIFICATION_FAILED, failure.code)
        assertInstanceOf(UnconfirmedSettlementException::class.java, failure)
    }

    @Test
    fun `a second 402 releases the hold and pays again under a fresh one`() {
        val engine = engine()
        paidAnswers +=
            {
                MockResponse
                    .Builder()
                    .code(402)
                    .setHeader(Challenges.PAYMENT_REQUIRED_HEADER, vector["paymentRequired"].str())
                    .build()
            }

        assertEquals("quote", fetch(payer(engine)))

        assertEquals(2, signatures.size)
        assertEquals(1, unpaidRequests, "the retry answers the new challenge, never resending the request unpaid")
        assertEquals(BigInteger.valueOf(15_000), headroom(engine), "one payment counted")
    }

    @Test
    fun `a 402 on the last attempt fails with payment-failed and releases the hold`() {
        val engine = engine()
        repeat(2) {
            paidAnswers +=
                {
                    MockResponse
                        .Builder()
                        .code(402)
                        .setHeader(Challenges.PAYMENT_REQUIRED_HEADER, vector["paymentRequired"].str())
                        .build()
                }
        }

        val failure = refusal(payer(engine)).failure as SettlementOutcomeException

        assertEquals(SettlementOutcomeKind.RETRYABLE_WITH_FRESH_AUTH, failure.kind)
        assertEquals(BigInteger.valueOf(25_000), headroom(engine))
    }

    @Test
    fun `settlement in progress resends the identical header after Retry-After`() {
        paidAnswers += {
            MockResponse
                .Builder()
                .code(409)
                .setHeader("Retry-After", "1")
                .build()
        }

        assertEquals("quote", fetch(payer(engine())))

        assertEquals(listOf(1_000L), sleeps)
        assertEquals(2, signatures.size)
        assertEquals(signatures[0], signatures[1], "the same payment, never a new authorization")
        assertEquals(3, stellar.rpcCalls.size, "signed once")
    }

    @Test
    fun `a 409 without Retry-After is an unknown outcome`() {
        paidAnswers += { MockResponse.Builder().code(409).build() }

        val failure = refusal(payer(engine())).failure

        assertInstanceOf(AmbiguousSettlementException::class.java, failure)
        assertEquals(TollwayErrorCode.OUTCOME_UNKNOWN, failure.code)
        assertEquals(1, signatures.size)
    }

    @Test
    fun `a 5xx after the signed request is an unknown outcome and is never re-signed`() {
        val engine = engine()
        paidAnswers += { MockResponse.Builder().code(502).build() }

        val failure = refusal(payer(engine)).failure

        assertInstanceOf(AmbiguousSettlementException::class.java, failure)
        assertEquals(1, signatures.size)
        assertEquals(BigInteger.valueOf(25_000), headroom(engine), "released, as the TypeScript client does")
    }

    @Test
    fun `a 4xx after the signed request is fatal`() {
        paidAnswers += { MockResponse.Builder().code(400).build() }

        val failure = refusal(payer(engine())).failure as SettlementOutcomeException

        assertEquals(SettlementOutcomeKind.FATAL, failure.kind)
        assertEquals(TollwayErrorCode.PAYMENT_FAILED, failure.code)
    }

    @Test
    fun `the java net http wrapper pays the same way`() {
        val engine = engine()
        val client = TollwayHttpClient(HttpClient.newHttpClient(), payer(engine))

        val response =
            client.send(
                HttpRequest.newBuilder(server.url("/quotes").toUri()).GET().build(),
                HttpResponse.BodyHandlers.ofString(),
            )

        assertEquals(200, response.statusCode())
        assertEquals("quote", response.body())
        assertEquals(listOf(vector["paymentSignature"].str()), signatures)
        assertEquals(BigInteger.valueOf(15_000), headroom(engine))
    }

    @Test
    fun `a response that is not a 402 passes through untouched`() {
        paidAnswers.clear()
        val passthrough = MockWebServer()
        passthrough.enqueue(
            MockResponse
                .Builder()
                .code(200)
                .body("free")
                .build(),
        )
        passthrough.start()
        passthrough.use {
            val body =
                okHttp(payer(engine())).newCall(Request.Builder().url(it.url("/free")).build()).execute().use { response ->
                    response.body.string()
                }
            assertEquals("free", body)
        }
        assertTrue(signatures.isEmpty())
    }

    private companion object {
        const val ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA"
        const val PAYEE = "GCTHD7TCXZCPI4FYJNSE6EPX5PCBWY4H63RIOS7RN2KKPDP5LIZVAHSG"
    }
}
