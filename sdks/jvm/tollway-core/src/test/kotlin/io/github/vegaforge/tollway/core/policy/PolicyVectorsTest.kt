package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.Amounts
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.testsupport.Vectors
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import io.github.vegaforge.tollway.testsupport.get
import io.github.vegaforge.tollway.testsupport.str
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.TestFactory
import java.time.Clock
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset

/** Every case in spec/vectors/policy.json: decision, full trace, channel opens, quarantine and invalid policies. */
class PolicyVectorsTest {
    /** A clock the test moves by hand. */
    class ManualClock(
        var now: Instant,
    ) : Clock() {
        override fun getZone(): ZoneId = ZoneOffset.UTC

        override fun withZone(zone: ZoneId): Clock = this

        override fun instant(): Instant = now
    }

    @TestFactory
    fun policyVectors(): List<DynamicTest> {
        val vectors = Vectors.load("policy.json")["vectors"]!!.jsonArray
        assertTrue(vectors.size >= 60, "expected at least 60 policy vectors")
        return vectors.map { raw ->
            val vector = raw.jsonObject
            DynamicTest.dynamicTest(vector["name"].str()) { run(vector) }
        }
    }

    private fun intent(raw: JsonElement?): PaymentIntent =
        PaymentIntent(
            raw["payee"].str(),
            raw["resource"].str(),
            Amounts.parse(raw["amount"].str()),
            raw["asset"].str(),
            SettlementModel.fromWire(raw["model"].str())!!,
        )

    private fun run(vector: JsonObject) {
        val why = vector["why"].str()
        val error = vector["error"]
        if (error != null) {
            val failure = assertThrowsWith<PolicyValidationException> { Policy.parse(vector["policy"]!!) }
            assertEquals(error["code"].str(), failure.code.wire)
            assertEquals(TollwayErrorCode.INVALID_POLICY, failure.code)
            val expectedPath = error["expectedPath"].str()
            assertTrue(failure.issues.any { it.path.joinToString(".") == expectedPath }, "$why: ${failure.issues}")
            val expected =
                error["issues"]!!.jsonArray.map { issue ->
                    PolicyIssue(issue["path"]!!.jsonArray.map { it.jsonPrimitive.content }, issue["message"].str())
                }
            assertEquals(expected, failure.issues, why)
            return
        }

        val history = vector["history"]!!.jsonArray
        val now = Instant.parse(vector["now"].str())
        val clock = ManualClock(history.firstOrNull()?.let { Instant.parse(it["at"].str()) } ?: now)
        val engine = PolicyEngine(Policy.parse(vector["policy"]!!), clock)
        val quarantine = MemoryQuarantine(clock)
        replay(history, clock, engine, quarantine)
        clock.now = now
        check(vector, engine, quarantine)
    }

    private fun replay(
        history: JsonArray,
        clock: ManualClock,
        engine: PolicyEngine,
        quarantine: MemoryQuarantine,
    ) {
        for (event in history) {
            clock.now = Instant.parse(event["at"].str())
            val input = event["input"]
            when (val kind = event["kind"].str()) {
                "payment" -> {
                    engine.record(intent(event["intent"]))
                }

                "attempt" -> {
                    engine.recordAttempt(intent(event["intent"]))
                }

                "quarantine" -> {
                    val drift = input["drift"]
                    quarantine.quarantine(
                        input["counterparty"].str(),
                        input["reason"].str(),
                        QuarantineDrift(drift["kind"].str(), drift["detail"].str(), drift["channelId"]?.str()),
                    )
                }

                "release" -> {
                    quarantine.release(input["counterparty"].str(), input["releasedBy"].str())
                }

                else -> {
                    error("unknown history kind $kind")
                }
            }
        }
    }

    private fun check(
        vector: JsonObject,
        engine: PolicyEngine,
        quarantine: MemoryQuarantine,
    ) {
        val why = vector["why"].str()
        val request = vector["request"]!!
        val intent = intent(request["intent"])
        val trace = engine.evaluate(intent)
        val decision = engine.decide(intent)
        assertEquals(vector["decision"], decision.toJson(), why)
        assertEquals(vector["trace"], trace.toJson(), why)

        vector["channelOpen"]?.let { expected ->
            val open = request["channelOpen"]
            val result = engine.evaluateChannelOpen(open["payee"].str(), open["asset"].str(), Amounts.parse(open["deposit"].str()))
            assertEquals(expected["allowed"]!!.jsonPrimitive.content.toBoolean(), result.allowed, why)
            assertEquals(expected["wouldBlock"]!!.jsonPrimitive.content.toBoolean(), result.wouldBlock, why)
            assertEquals(expected["rule"].takeUnless { it is JsonNull }?.str(), result.rule, why)
            assertEquals(expected["detail"].str(), result.detail, why)
        }

        vector["quarantine"]?.let { expected ->
            assertEquals(expected["active"], quarantine.lookup(intent.payee)?.toJson() ?: JsonNull, why)
            assertEquals(expected["history"], JsonArray(quarantine.history(intent.payee).map { it.toJson() }), why)
        }
    }
}
