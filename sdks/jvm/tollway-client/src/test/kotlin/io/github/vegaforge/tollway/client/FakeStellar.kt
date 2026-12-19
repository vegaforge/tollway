package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.json.CanonicalJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.RecordedRequest
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

/**
 * Soroban RPC at `/rpc` and Horizon at `/ledgers`, answering with the canned
 * responses the TypeScript vector was generated against. Simulations
 * alternate, first then second, so the payload is the same on every payment.
 */
internal class FakeStellar(
    private val vector: JsonObject = ClientVectors.x402,
) {
    val rpcCalls: MutableList<String> = CopyOnWriteArrayList()
    private val simulations = AtomicInteger()

    val clock: Clock = Clock.fixed(Instant.ofEpochMilli((vector["nowMs"] as JsonPrimitive).content.toLong()), ZoneOffset.UTC)

    /** Answers [request] when it is for RPC or Horizon, else `null`. */
    fun answer(request: RecordedRequest): MockResponse? {
        val path = request.url.encodedPath
        return when {
            path == "/rpc" -> rpc(request)
            path == "/ledgers" -> horizon()
            else -> null
        }
    }

    fun dispatcher(next: (RecordedRequest) -> MockResponse = { MockResponse(code = 404) }): Dispatcher =
        object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse = answer(request) ?: next(request)
        }

    private fun rpc(request: RecordedRequest): MockResponse {
        val call = Json.parseToJsonElement(request.body!!.utf8()).jsonObject
        val method = call["method"]!!.jsonPrimitive.content
        rpcCalls += method
        val result: JsonElement =
            when (method) {
                "getLatestLedger" -> vector["latestLedger"]!!
                "simulateTransaction" -> (vector["simulations"] as JsonArray)[simulations.getAndIncrement() % 2]
                else -> error("unexpected RPC method $method")
            }
        val body = JsonObject(mapOf("jsonrpc" to JsonPrimitive("2.0"), "id" to call["id"]!!, "result" to result))
        return json(body)
    }

    private fun horizon(): MockResponse {
        val records = (vector["ledgerCloseTimes"] as JsonArray).map { JsonObject(mapOf("closed_at" to it)) }
        return json(JsonObject(mapOf("_embedded" to JsonObject(mapOf("records" to JsonArray(records))))))
    }

    private fun json(body: JsonElement): MockResponse =
        MockResponse
            .Builder()
            .code(200)
            .setHeader("Content-Type", "application/json")
            .body(CanonicalJson.stringify(body))
            .build()
}
