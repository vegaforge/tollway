package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import org.stellar.sdk.Account
import org.stellar.sdk.Address
import org.stellar.sdk.Auth
import org.stellar.sdk.Network
import org.stellar.sdk.SorobanServer
import org.stellar.sdk.StrKey
import org.stellar.sdk.TimeBounds
import org.stellar.sdk.Transaction
import org.stellar.sdk.TransactionBuilder
import org.stellar.sdk.TransactionPreconditions
import org.stellar.sdk.operations.InvokeHostFunctionOperation
import org.stellar.sdk.responses.sorobanrpc.SimulateTransactionResponse
import org.stellar.sdk.scval.Scv
import org.stellar.sdk.xdr.SCValType
import org.stellar.sdk.xdr.SorobanAuthorizationEntry
import org.stellar.sdk.xdr.SorobanCredentialsType
import java.io.IOException
import java.math.BigInteger
import java.time.Clock
import java.time.DateTimeException
import java.time.Instant

/**
 * Where the x402 `exact` scheme reaches the Stellar network. Testnet defaults
 * to the public Soroban RPC and Horizon; mainnet has no public RPC default, so
 * [rpcUrl] is required there, as in `@x402/stellar`.
 */
public data class StellarEndpoints
    @JvmOverloads
    constructor(
        val rpcUrl: String? = null,
        val horizonUrl: String? = null,
    ) {
        internal fun rpc(network: StellarNetwork): String =
            rpcUrl ?: when (network) {
                StellarNetwork.TESTNET -> {
                    "https://soroban-testnet.stellar.org"
                }

                StellarNetwork.MAINNET -> {
                    throw TollwayException(
                        TollwayErrorCode.PAYMENT_FAILED,
                        "x402 on Stellar mainnet needs an explicit Soroban RPC URL; there is no public default",
                    )
                }
            }

        internal fun horizon(network: StellarNetwork): String =
            (
                horizonUrl ?: when (network) {
                    StellarNetwork.TESTNET -> "https://horizon-testnet.stellar.org"
                    StellarNetwork.MAINNET -> "https://horizon.stellar.org"
                }
            ).trimEnd('/')
    }

/**
 * The client side of x402's `exact` scheme on Stellar, after
 * `@x402/stellar` 2.31.0 `ExactStellarScheme.createPaymentPayload`: a
 * fee-sponsored SEP-41 `transfer` from the signer to `payTo`, simulated, its
 * authorization entry signed until a ledger the timeout allows, and
 * re-simulated. The envelope carries no transaction signature; the
 * facilitator sponsors and submits it.
 */
internal class ExactStellarScheme(
    private val signer: X402Signer,
    private val network: StellarNetwork,
    private val endpoints: StellarEndpoints,
    private val http: OkHttpClient,
    private val clock: Clock,
) {
    private val passphrase: Network = if (network == StellarNetwork.MAINNET) Network.PUBLIC else Network.TESTNET

    /**
     * The `PaymentPayload` for [requirements], one option of [paymentRequired]:
     * `{x402Version, payload: {transaction}, extensions?, resource, accepted}`,
     * keys in the order `@x402/core`'s client writes them.
     */
    fun paymentPayload(
        paymentRequired: JsonObject,
        requirements: JsonObject,
    ): JsonObject {
        val transaction = signedTransaction(requirements)
        return JsonObject(
            buildMap {
                put("x402Version", paymentRequired["x402Version"] ?: JsonPrimitive(X402_VERSION))
                put("payload", JsonObject(mapOf("transaction" to JsonPrimitive(transaction))))
                paymentRequired["extensions"]?.let { put("extensions", it) }
                paymentRequired["resource"]?.let { put("resource", it) }
                put("accepted", requirements)
            },
        )
    }

    private fun signedTransaction(requirements: JsonObject): String {
        val terms = validate(requirements)
        val rpc = SorobanServer(endpoints.rpc(network), http)
        val currentLedger = rpc.latestLedger.sequence.toLong()
        val ledgerSeconds = estimatedLedgerCloseSeconds()
        val maxLedger = currentLedger + ceilDiv(terms.maxTimeoutSeconds, ledgerSeconds)
        val maxTime = Math.floorDiv(clock.millis(), MILLIS_PER_SECOND) + TX_TIMEOUT_SECONDS
        val preconditions = TransactionPreconditions.builder().timeBounds(TimeBounds(0, maxTime)).build()

        val transfer =
            InvokeHostFunctionOperation
                .invokeContractFunctionOperationBuilder(
                    terms.asset,
                    "transfer",
                    listOf(Scv.toAddress(signer.address), Scv.toAddress(terms.payTo), Scv.toInt128(terms.amount)),
                ).build()
        val draft = build(transfer, preconditions, null)
        val first = checkedSimulation(rpc, draft, terms)
        val assembled = SorobanServer.assembleTransaction(draft, first)

        val pending = unsignedAddresses(assembled)
        if (signer.address !in pending || pending.size > 1) {
            fail("Expected to sign with [${signer.address}], but got [${pending.joinToString(", ")}]")
        }
        val operation = assembled.operations[0] as InvokeHostFunctionOperation
        val authSigner = Auth.Signer { preimage -> signer.signAuthEntry(preimage) }
        val signedAuth =
            operation.auth.map { entry ->
                if (addressOf(entry) == signer.address) Auth.authorizeEntry(entry, authSigner, maxLedger, passphrase, null) else entry
            }
        val signed = build(operation.toBuilder().auth(signedAuth).build(), preconditions, assembled)
        val second = checkedSimulation(rpc, signed, terms)
        val final = SorobanServer.assembleTransaction(signed, second)
        val unexpected = unsignedAddresses(final)
        if (unexpected.isNotEmpty()) fail("unexpected signer(s) required: [${unexpected.joinToString(", ")}]")
        return final.toEnvelopeXdrBase64()
    }

    /**
     * A transaction from the null account at sequence 1, base fee 100, as
     * `AssembledTransaction.build` makes one. With [assembled], it carries
     * that transaction's Soroban data, as the JS SDK's in-place auth update
     * leaves it before the second simulation.
     */
    private fun build(
        operation: InvokeHostFunctionOperation,
        preconditions: TransactionPreconditions,
        assembled: Transaction?,
    ): Transaction {
        val builder =
            TransactionBuilder(Account(NULL_ACCOUNT, 0L), passphrase)
                .setBaseFee(BASE_FEE)
                .addPreconditions(preconditions)
                .addOperation(operation)
        assembled?.sorobanData?.let { builder.setSorobanData(it) }
        return builder.build()
    }

    private data class Terms(
        val asset: String,
        val payTo: String,
        val amount: BigInteger,
        val maxTimeoutSeconds: Long,
    )

    private fun validate(requirements: JsonObject): Terms {
        val amount = requirements.text("amount")
        val payTo = requirements.text("payTo").orEmpty()
        val asset = requirements.text("asset").orEmpty()
        val problem =
            when {
                amount == null || !Challenges.isInteger(amount) || amount.toBigInteger().signum() == 0 -> {
                    "Invalid amount: $amount. Amount must be a positive integer."
                }

                requirements.text("scheme") != "exact" -> {
                    "Unsupported scheme: ${requirements.text("scheme")}"
                }

                requirements.text("network") != network.caip2 -> {
                    "Unsupported Stellar network: ${requirements.text("network")}"
                }

                !validDestination(payTo) -> {
                    "Invalid Stellar destination address: $payTo"
                }

                !StrKey.isValidContract(asset) -> {
                    "Invalid Stellar asset address: $asset"
                }

                else -> {
                    null
                }
            }
        problem?.let { fail("Invalid input parameters for creating Stellar payment, cause: Error: $it") }
        val extra = requirements["extra"] as? JsonObject
        if ((extra?.get("areFeesSponsored") as? JsonPrimitive)?.booleanOrNull != true) {
            fail("Exact scheme requires areFeesSponsored to be true")
        }
        val timeout = (requirements["maxTimeoutSeconds"] as? JsonPrimitive)?.content?.toLongOrNull()
        if (timeout == null || timeout <= 0) fail("maxTimeoutSeconds must be a positive integer")
        return Terms(asset, payTo, amount!!.toBigInteger(), timeout)
    }

    private fun validDestination(address: String): Boolean =
        StrKey.isValidEd25519PublicKey(address) || StrKey.isValidContract(address) || StrKey.isValidMed25519PublicKey(address)

    private fun checkedSimulation(
        rpc: SorobanServer,
        transaction: Transaction,
        terms: Terms,
    ): SimulateTransactionResponse {
        val simulation = rpc.simulateTransaction(transaction)
        if (simulation.restorePreamble != null) {
            fail("Stellar simulation result has type \"RESTORE\"; the ledger entries for ${terms.asset} need restoring first")
        }
        simulation.error?.let { fail("Stellar simulation failed: $it") }
        return simulation
    }

    /**
     * Seconds per ledger from the last 20 ledgers on Horizon, as
     * `getEstimatedLedgerCloseTimeSeconds` computes it. Horizon only tunes the
     * authorization's lifetime, so when it cannot answer the estimate is the
     * scheme's own default of 5 seconds, exactly as `@x402/stellar` does.
     */
    private fun estimatedLedgerCloseSeconds(): Long {
        val records = recentLedgerCloseTimes()
        if (records.size < 2) return DEFAULT_LEDGER_SECONDS
        val newest = records.first().toEpochMilli()
        val oldest = records.last().toEpochMilli()
        val seconds = ceilDiv(newest - oldest, MILLIS_PER_SECOND * (records.size - 1))
        return if (seconds > 0) seconds else DEFAULT_LEDGER_SECONDS
    }

    /** Close times of the newest ledgers, newest first; empty when Horizon cannot answer. */
    private fun recentLedgerCloseTimes(): List<Instant> {
        val url = "${endpoints.horizon(network)}/ledgers?limit=$HORIZON_SAMPLE&order=desc"
        return try {
            http.newCall(Request.Builder().url(url).build()).execute().use { response ->
                if (response.isSuccessful) ledgerRecords(Json.parseToJsonElement(response.body.string())) else emptyList()
            }
        } catch (expectedOutage: IOException) {
            // Horizon down: the scheme's default estimate applies, as in @x402/stellar.
            emptyList()
        } catch (expectedBadPage: IllegalArgumentException) {
            // Not JSON, or not the ledgers page shape: the same default.
            emptyList()
        } catch (expectedBadTime: DateTimeException) {
            // A closed_at that is not an ISO instant: the same default.
            emptyList()
        }
    }

    private fun ledgerRecords(page: JsonElement): List<Instant> {
        val records = ((page as? JsonObject)?.get("_embedded") as? JsonObject)?.get("records") as? JsonArray ?: return emptyList()
        return records.map { record ->
            val closedAt = (record as? JsonObject)?.text("closed_at") ?: throw IllegalArgumentException("a ledger record has no closed_at")
            Instant.parse(closedAt)
        }
    }

    private fun unsignedAddresses(transaction: Transaction): List<String> {
        val operation =
            transaction.operations.singleOrNull() as? InvokeHostFunctionOperation
                ?: fail("Expected transaction with exactly one InvokeHostFunction operation")
        return operation.auth.mapNotNull { entry ->
            val credentials = Auth.getAddressCredentials(entry.credentials) ?: return@mapNotNull null
            if (credentials.signature.discriminant == SCValType.SCV_VOID) {
                Address.fromSCAddress(credentials.address).toString()
            } else {
                null
            }
        }
    }

    private fun addressOf(entry: SorobanAuthorizationEntry): String? {
        if (entry.credentials.discriminant == SorobanCredentialsType.SOROBAN_CREDENTIALS_SOURCE_ACCOUNT) return null
        val credentials = Auth.getAddressCredentials(entry.credentials) ?: return null
        return Address.fromSCAddress(credentials.address).toString()
    }

    private fun fail(message: String): Nothing = throw TollwayException(TollwayErrorCode.PAYMENT_FAILED, message)

    private companion object {
        const val X402_VERSION = 2
        const val NULL_ACCOUNT = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"
        const val BASE_FEE = 100L
        const val TX_TIMEOUT_SECONDS = 300L
        const val MILLIS_PER_SECOND = 1000L
        const val DEFAULT_LEDGER_SECONDS = 5L
        const val HORIZON_SAMPLE = 20

        fun ceilDiv(
            numerator: Long,
            denominator: Long,
        ): Long = -Math.floorDiv(-numerator, denominator)
    }
}
