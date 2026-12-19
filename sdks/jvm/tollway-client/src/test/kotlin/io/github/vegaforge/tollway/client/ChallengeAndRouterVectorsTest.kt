package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.policy.MemoryQuarantine
import io.github.vegaforge.tollway.core.policy.QuarantineDrift
import io.github.vegaforge.tollway.core.router.ChannelThreshold
import io.github.vegaforge.tollway.core.router.DefaultModelRouter
import io.github.vegaforge.tollway.core.router.RouteInput
import io.github.vegaforge.tollway.core.router.TrafficSnapshot
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import io.github.vegaforge.tollway.testsupport.get
import io.github.vegaforge.tollway.testsupport.str
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.TestFactory

/** Every challenge and router vector the TypeScript client produced, replayed against the JVM port. */
class ChallengeAndRouterVectorsTest {
    @TestFactory
    fun `challenge vectors`(): List<DynamicTest> =
        ClientVectors.section("challenge").map { vector ->
            DynamicTest.dynamicTest(vector["name"].str()) { challenge(vector) }
        }

    @TestFactory
    fun `router vectors`(): List<DynamicTest> =
        ClientVectors.section("router").map { vector ->
            DynamicTest.dynamicTest(vector["name"].str()) { route(vector) }
        }

    private fun challenge(vector: JsonObject) {
        val headers = LinkedHashMap<String, MutableList<String>>()
        (vector["headers"] as JsonArray).forEach { pair ->
            val (name, value) = (pair as JsonArray).map { it.str() }
            headers.getOrPut(name) { ArrayList() } += value
        }
        val request = vector["request"]
        val url = request["url"].str()
        val body = (request["body"] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content?.toByteArray(Charsets.UTF_8) ?: ByteArray(0)
        val network = StellarNetwork.fromWire(vector["network"].str())!!
        val read = { Challenges.bindToBody(Challenges.offer(headers, url, network), headers, body) }
        expect(vector["expected"] as JsonObject, read) { offer -> assertEquals(vector["expected"]["offer"], offer.toJson()) }
    }

    private fun route(vector: JsonObject) {
        val options = vector["options"]
        val input = vector["input"] as JsonObject
        val counterparty = input["counterparty"].str()
        val quarantined = (input["quarantined"] as? JsonPrimitive)?.booleanOrNull == true
        val decide = {
            val quarantine = MemoryQuarantine()
            if (quarantined) quarantine.quarantine(counterparty, "vector", QuarantineDrift("test", "vector"))
            val router = DefaultModelRouter(quarantine, threshold(options["channelThreshold"]), threshold(options["demotionThreshold"]))
            router.decide(
                RouteInput(
                    counterparty,
                    input["resource"].str(),
                    input["offer"]?.let { PaymentOffer.fromJson(it) },
                    input["traffic"]?.let { TrafficSnapshot(it["requestsPerMinute"].long(), it["windowSeconds"].long()) },
                    input["override"]?.let { model(it.str()) },
                    (input["allowedModels"] as? JsonArray)?.map { model(it.str()) },
                ),
            )
        }
        expect(vector["expected"] as JsonObject, decide) { decision ->
            assertEquals(vector["expected"]["decision"]["model"].str(), decision.model.wire)
            assertEquals(vector["expected"]["decision"]["reason"].str(), decision.reason.wire)
        }
    }

    private fun <T> expect(
        expected: JsonObject,
        run: () -> T,
        check: (T) -> Unit,
    ) {
        val error = expected["error"]
        if (error == null) {
            check(run())
            return
        }
        val thrown = assertThrowsWith<TollwayException> { run() }
        assertEquals(error["code"].str(), thrown.code.wire)
        assertEquals(error["message"].str(), thrown.message)
    }

    private fun threshold(json: kotlinx.serialization.json.JsonElement?): ChannelThreshold? =
        json?.let { ChannelThreshold(it["requestsPerMinute"].long(), it["minWindowSeconds"].long()) }

    private fun model(wire: String): SettlementModel = SettlementModel.fromWire(wire)!!

    private fun kotlinx.serialization.json.JsonElement?.long(): Long = (this as JsonPrimitive).content.toLong()
}
