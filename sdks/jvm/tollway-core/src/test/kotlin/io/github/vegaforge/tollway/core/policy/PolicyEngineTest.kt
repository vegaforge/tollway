package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.policy.PolicyVectorsTest.ManualClock
import io.github.vegaforge.tollway.testsupport.assertThrowsWith
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.math.BigInteger
import java.nio.file.Files
import java.nio.file.Path
import java.time.Duration
import java.time.Instant
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class PolicyEngineTest {
    private fun pay(amount: Long = 1): PaymentIntent = PaymentIntent("GSERVICE", "/api/quotes", BigInteger.valueOf(amount), "USDC:GA5Z")

    private fun engine(
        json: String,
        clock: ManualClock = ManualClock(Instant.parse("2026-06-10T12:00:00Z")),
        ttl: Duration = PolicyEngine.DEFAULT_RESERVATION_TTL,
    ): PolicyEngine = PolicyEngine(Policy.parse(json), clock, ttl)

    @Test
    fun `100 concurrent reservations against a budget for 10 hold exactly 10`() {
        val engine = engine("""{"policyVersion":1,"budgets":{"daily":"10"}}""")
        val pool = Executors.newFixedThreadPool(32)
        val start = CountDownLatch(1)
        val granted = AtomicInteger()
        val holds = java.util.concurrent.ConcurrentLinkedQueue<PolicyReservation>()
        repeat(100) {
            pool.execute {
                start.await()
                engine.reserve(pay()).reservation?.let {
                    granted.incrementAndGet()
                    holds += it
                }
            }
        }
        start.countDown()
        pool.shutdown()
        assertTrue(pool.awaitTermination(30, TimeUnit.SECONDS))
        assertEquals(10, granted.get())

        val committer = Executors.newFixedThreadPool(8)
        holds.forEach { hold -> committer.execute { engine.commit(hold) } }
        committer.shutdown()
        assertTrue(committer.awaitTermination(30, TimeUnit.SECONDS))
        assertEquals(BigInteger.ZERO, engine.headroom("USDC:GA5Z", "GSERVICE").headroom)
        assertFalse(engine.decide(pay()).allowed)
    }

    @Test
    fun `released and expired holds return their spend`() {
        val clock = ManualClock(Instant.parse("2026-06-10T12:00:00Z"))
        val engine = engine("""{"budgets":{"total":"10"}}""", clock, Duration.ofSeconds(30))
        val first = engine.reserve(pay(6)).reservation!!
        assertNull(engine.reserve(pay(6)).reservation, "a second hold must not fit beside the first")
        engine.release(first)
        engine.release(first)
        val second = engine.reserve(pay(6)).reservation!!
        assertEquals(BigInteger.valueOf(4), engine.headroom("USDC:GA5Z", "GSERVICE").headroom)
        clock.now = clock.now.plusSeconds(31)
        assertTrue(engine.evaluate(pay(10)).allowed, "an expired hold returns its spend")
        assertEquals(BigInteger.TEN, engine.headroom("USDC:GA5Z", "GSERVICE").headroom)
        engine.commit(second)
        engine.commit(second)
        assertEquals(BigInteger.valueOf(4), engine.headroom("USDC:GA5Z", "GSERVICE").headroom)
    }

    @Test
    fun `commit after release and unknown reservations are refused`() {
        val engine = engine("""{"budgets":{"total":"10"}}""")
        val hold = engine.reserve(pay()).reservation!!
        engine.release(hold)
        val released = assertThrowsWith<TollwayException> { engine.commit(hold) }
        assertEquals(TollwayErrorCode.POLICY_RESERVATION, released.code)
        val stranger = assertThrowsWith<TollwayException> { engine.commit(PolicyReservation("reservation-99", Instant.EPOCH)) }
        assertEquals(TollwayErrorCode.POLICY_RESERVATION, stranger.code)
        val committed = engine.reserve(pay()).reservation!!
        engine.commit(committed)
        assertEquals(TollwayErrorCode.POLICY_RESERVATION, assertThrowsWith<TollwayException> { engine.release(committed) }.code)
    }

    @Test
    fun `daily budget in New York resets at local midnight across spring forward`() {
        // 2026-03-08 is 23 hours long in America/New_York: midnight is 05:00Z, the next midnight 04:00Z.
        val clock = ManualClock(Instant.parse("2026-03-08T05:00:00Z"))
        val engine = engine("""{"budgets":{"daily":"100","timezone":"America/New_York"}}""", clock)
        engine.record(pay(100))
        clock.now = Instant.parse("2026-03-09T03:59:59.999Z")
        val late = engine.evaluate(pay())
        assertEquals(TraceWindow.CalendarDay("2026-03-08", "America/New_York"), late.entries[2].window)
        assertFalse(late.allowed)
        clock.now = Instant.parse("2026-03-09T04:00:00Z")
        val next = engine.evaluate(pay())
        assertEquals(TraceWindow.CalendarDay("2026-03-09", "America/New_York"), next.entries[2].window)
        assertTrue(next.allowed)
    }

    @Test
    fun `daily budget in London spans 25 hours on fall back`() {
        // 2026-10-25 is 25 hours long in Europe/London: midnight is 23:00Z the day before, the next 00:00Z.
        val clock = ManualClock(Instant.parse("2026-10-24T23:00:00Z"))
        val engine = engine("""{"budgets":{"daily":"100","timezone":"Europe/London"}}""", clock)
        engine.record(pay(100))
        clock.now = Instant.parse("2026-10-25T23:59:59.999Z")
        assertFalse(engine.decide(pay()).allowed)
        clock.now = Instant.parse("2026-10-26T00:00:00Z")
        assertTrue(engine.decide(pay()).allowed)
    }

    @Test
    fun `a clock that steps back does not reopen a spent period`() {
        val clock = ManualClock(Instant.parse("2026-06-11T00:00:01Z"))
        val engine = engine("""{"budgets":{"daily":"100"}}""", clock)
        engine.record(pay(100))
        clock.now = Instant.parse("2026-06-10T23:59:59Z")
        assertFalse(engine.decide(pay()).allowed)
    }

    @Test
    fun `dry-run allows but marks the would-be block`() {
        val engine = engine("""{"mode":"dry-run","budgets":{"total":"1"}}""")
        val trace = engine.evaluate(pay(2))
        assertTrue(trace.allowed)
        assertTrue(trace.wouldBlock)
        assertEquals("budget-total", trace.blockedBy)
    }

    @Test
    fun `unknown keys are refused at their own path`() {
        val failure =
            assertThrowsWith<PolicyValidationException> {
                Policy.parse("""{"perService":{"GA":{"cap":"1","capp":"2"}},"anomaly":{"adaptive":{"kind":"ewma","x":1}}}""")
            }
        val paths = failure.issues.map { it.pathLabel() }
        assertTrue("perService.GA.capp" in paths, paths.toString())
        assertTrue("anomaly.adaptive.x" in paths, paths.toString())
        assertTrue("anomaly.adaptive.smoothing" in paths, paths.toString())
    }

    @Test
    fun `amounts must be integer strings`() {
        for (bad in listOf("1.5", "-1", "1e3", " 1", "")) {
            val failure = assertThrowsWith<PolicyValidationException> { Policy.parse("""{"budgets":{"daily":"$bad"}}""") }
            assertEquals(listOf("budgets", "daily"), failure.issues.single().path)
        }
        val number = assertThrowsWith<PolicyValidationException> { Policy.parse("""{"budgets":{"daily":100}}""") }
        assertEquals("Invalid input: expected string, received number", number.issues.single().message)
    }

    @Test
    fun `unversioned and version 0 documents migrate`() {
        assertEquals(0, Policy.parse("{}").migratedFrom)
        assertEquals(0, Policy.parse("""{"policyVersion":0}""").migratedFrom)
        assertNull(Policy.parse("""{"policyVersion":1}""").migratedFrom)
        assertThrowsWith<PolicyValidationException> { Policy.parse("""{"policyVersion":"1"}""") }
        assertThrowsWith<PolicyValidationException> { Policy.parse("[]") }
    }

    @Test
    fun `duplicate keys in policy text are refused`() {
        val failure = assertThrowsWith<TollwayException> { Policy.parse("""{"budgets":{"daily":"1","daily":"9"}}""") }
        assertEquals(TollwayErrorCode.INVALID_POLICY, failure.code)
    }

    @Test
    fun `loader reports read, json and validation failures`(
        @TempDir dir: Path,
    ) {
        val missing = assertThrowsWith<PolicyLoadException> { PolicyLoader.load(dir.resolve("absent.json")) }
        assertEquals(PolicyLoadErrorKind.READ, missing.kind)
        val broken = Files.writeString(dir.resolve("broken.json"), "{")
        assertEquals(PolicyLoadErrorKind.JSON, assertThrowsWith<PolicyLoadException> { PolicyLoader.load(broken) }.kind)
        val invalid = Files.writeString(dir.resolve("invalid.json"), """{"budgets":{"dialy":"1"}}""")
        val failure = assertThrowsWith<PolicyLoadException> { PolicyLoader.load(invalid) }
        assertEquals(PolicyLoadErrorKind.VALIDATION, failure.kind)
        assertEquals(listOf(PolicyIssue(listOf("budgets", "dialy"), "unrecognized key")), failure.issues)
        assertEquals(TollwayErrorCode.INVALID_POLICY, failure.code)
        val good = Files.writeString(dir.resolve("good.json"), """{"budgets":{"daily":"1"}}""")
        assertEquals(BigInteger.ONE, PolicyLoader.load(good).budgets?.daily)
    }

    @Test
    fun `rate limit counts attempts through admit`() {
        val engine = engine("""{"rateLimit":{"requestsPerMinute":2,"count":"attempts"}}""")
        assertTrue(engine.admit(pay()).allowed)
        assertTrue(engine.admit(pay()).allowed)
        val third = engine.admit(pay())
        assertFalse(third.allowed)
        assertEquals("rate-limit", third.blockedBy)
    }

    @Test
    fun `quarantine auto-release records the expiry`() {
        val clock = ManualClock(Instant.parse("2026-06-10T12:00:00Z"))
        val quarantine = MemoryQuarantine(clock, Duration.ofMinutes(1))
        quarantine.quarantine("GSERVICE", "drift", QuarantineDrift("under-settled", "short"))
        assertNotNull(quarantine.lookup("GSERVICE"))
        clock.now = clock.now.plusSeconds(60)
        assertNull(quarantine.lookup("GSERVICE"))
        assertEquals("auto-expiry", quarantine.history().single().releasedBy)
    }
}
