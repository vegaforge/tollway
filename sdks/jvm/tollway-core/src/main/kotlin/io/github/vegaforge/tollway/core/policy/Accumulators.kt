package io.github.vegaforge.tollway.core.policy

import java.math.BigInteger
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.temporal.TemporalAdjusters

/**
 * Calendar periods in an IANA zone, after packages/core/src/budget-period.ts.
 * A period id such as `day:2026-06-10@America/New_York` sorts in time order
 * within one zone, which keeps [PeriodSpendLedger] monotonic.
 */
internal object CalendarPeriods {
    enum class Kind { DAY, WEEK, MONTH }

    private const val MONTH_ID_LENGTH = 7

    fun id(
        kind: Kind,
        epochMillis: Long,
        timezone: String,
        weekStart: WeekStart = WeekStart.MONDAY,
    ): String {
        val local: LocalDate = Instant.ofEpochMilli(epochMillis).atZone(TimeZones.zone(timezone)).toLocalDate()
        return when (kind) {
            Kind.DAY -> {
                "day:$local@$timezone"
            }

            Kind.MONTH -> {
                "month:${local.toString().substring(0, MONTH_ID_LENGTH)}@$timezone"
            }

            Kind.WEEK -> {
                val first = if (weekStart == WeekStart.MONDAY) DayOfWeek.MONDAY else DayOfWeek.SUNDAY
                "week:${local.with(TemporalAdjusters.previousOrSame(first))}@$timezone"
            }
        }
    }

    /** The date part of a period id, for example `2026-06-10` or `2026-06`. */
    fun date(periodId: String): String = periodId.substring(periodId.indexOf(':') + 1, periodId.indexOf('@'))
}

/**
 * Spend per calendar period and asset. The current period never moves
 * backwards, so a clock that steps back cannot reopen a spent period.
 */
internal class PeriodSpendLedger(
    private val periodOf: (Long) -> String,
) {
    private var current: String? = null
    private val spend = HashMap<String, BigInteger>()

    fun period(now: Long): String {
        val computed = periodOf(now)
        val known = current
        if (known == null || computed > known) {
            current = computed
            spend.keys.removeAll { !it.startsWith("$computed|") }
        }
        return current ?: computed
    }

    fun spent(
        now: Long,
        asset: String,
    ): BigInteger = spend["${period(now)}|$asset"] ?: BigInteger.ZERO

    fun add(
        now: Long,
        asset: String,
        amount: BigInteger,
    ) {
        spend.merge("${period(now)}|$asset", amount, BigInteger::add)
    }

    /** Adds to [periodId] only while it is still the current period. */
    fun addInPeriod(
        periodId: String,
        asset: String,
        amount: BigInteger,
    ) {
        if (periodId != current) return
        spend.merge("$periodId|$asset", amount, BigInteger::add)
    }
}

/**
 * A bucketed sliding-window sum, after packages/core/src/rolling-sum.ts. It
 * may count up to one bucket of spend that has just left the window, never
 * less than the true sum.
 */
internal class RollingSum(
    val windowMs: Long,
    bucketMs: Long? = null,
) {
    val bucketMs: Long = bucketMs ?: maxOf(1L, windowMs / BUCKETS)
    private val buckets = HashMap<Long, BigInteger>()

    init {
        require(windowMs > 0) { "windowMs must be positive, got $windowMs" }
        require(this.bucketMs in 1..windowMs) { "invalid bucketMs ${this.bucketMs}" }
    }

    private fun index(at: Long): Long = Math.floorDiv(at, bucketMs)

    fun add(
        now: Long,
        amount: BigInteger,
    ) {
        prune(now)
        buckets.merge(index(now), amount, BigInteger::add)
    }

    fun sum(now: Long): BigInteger {
        val cutoff = index(now - windowMs)
        return buckets.entries.filter { it.key >= cutoff }.fold(BigInteger.ZERO) { acc, e -> acc + e.value }
    }

    /** Drops expired buckets; true when nothing is left. */
    fun prune(now: Long): Boolean {
        val cutoff = index(now - windowMs)
        buckets.keys.removeAll { it < cutoff }
        return buckets.isEmpty()
    }

    private companion object {
        const val BUCKETS = 60L
    }
}

/**
 * Exact sliding-log rate limiter, after packages/core/src/rate-limit.ts. An
 * event exactly one window old still counts.
 */
internal class RateLimiter(
    config: RateLimit,
) {
    private class Window(
        val seconds: Long,
        val limit: Long,
    ) {
        val millis: Long = seconds * MILLIS
    }

    private val windows: List<Window> =
        config.windows?.map { Window(it.windowSeconds, it.limit) }
            ?: config.requestsPerMinute?.let { listOf(Window(SECONDS_PER_MINUTE, it)) }
            ?: emptyList()
    val count: RateLimitCount = config.count ?: RateLimitCount.SETTLEMENTS
    private val scope: RateLimitScope = config.scope ?: RateLimitScope.GLOBAL
    private val keyLimit: Long = config.perCounterpartyKeyLimit ?: DEFAULT_KEY_LIMIT
    private val longestMs: Long = windows.maxOfOrNull { it.millis } ?: 0
    private val maxLog: Long = windows.maxOfOrNull { it.limit } ?: 0
    private val logs = LinkedHashMap<String, ArrayDeque<Long>>()

    val enabled: Boolean get() = windows.isNotEmpty()

    private fun keyFor(payee: String): String = if (scope == RateLimitScope.GLOBAL) "" else payee

    private fun isActive(
        log: ArrayDeque<Long>,
        now: Long,
    ): Boolean = log.isNotEmpty() && now - log.last() <= longestMs

    private fun countIn(
        log: ArrayDeque<Long>,
        window: Window,
        now: Long,
    ): Long =
        log
            .asReversed()
            .takeWhile { now - it <= window.millis }
            .size
            .toLong()

    fun evaluate(
        payee: String,
        now: Long,
    ): PolicyTraceEntry {
        val key = keyFor(payee)
        val perCounterparty = scope == RateLimitScope.PER_COUNTERPARTY
        val where = if (perCounterparty) "per-counterparty rate limit for $payee" else "global rate limit"
        if (perCounterparty && key !in logs && logs.values.count { isActive(it, now) } >= keyLimit) {
            return keyLimitRefusal(where)
        }
        val (reported, reportedCount, failed) = tightest(logs[key] ?: ArrayDeque(), now)
        val projected = reportedCount + 1
        val what = if (count == RateLimitCount.ATTEMPTS) "attempts" else "settled payments"
        val detail =
            if (failed) {
                "$where exceeded: $reportedCount $what in the last ${reported.seconds} seconds, limit ${reported.limit}"
            } else {
                "$where: $projected of ${reported.limit} $what in the last ${reported.seconds} seconds"
            }
        return PolicyTraceEntry(
            RULE,
            RULE,
            true,
            if (failed) PolicyOutcome.FAIL else PolicyOutcome.PASS,
            BigInteger.valueOf(reported.limit),
            BigInteger.valueOf(reportedCount),
            BigInteger.valueOf(projected),
            TraceWindow.Sliding(reported.seconds),
            detail,
        )
    }

    /** The first full window, or else the one with the least room left, with its count. */
    private fun tightest(
        log: ArrayDeque<Long>,
        now: Long,
    ): Triple<Window, Long, Boolean> {
        var reported = windows.first()
        var reportedCount = -1L
        for (window in windows) {
            val inWindow = countIn(log, window, now)
            if (inWindow + 1 > window.limit) return Triple(window, inWindow, true)
            if (reportedCount < 0 || window.limit - inWindow < reported.limit - reportedCount) {
                reported = window
                reportedCount = inWindow
            }
        }
        return Triple(reported, reportedCount, false)
    }

    private fun keyLimitRefusal(where: String): PolicyTraceEntry {
        val first = windows.first()
        return PolicyTraceEntry(
            RULE,
            RULE,
            true,
            PolicyOutcome.FAIL,
            BigInteger.valueOf(first.limit),
            BigInteger.ZERO,
            BigInteger.ONE,
            TraceWindow.Sliding(first.seconds),
            "$where: already tracking $keyLimit active counterparties, the most perCounterpartyKeyLimit allows; " +
                "a new counterparty waits until one goes idle",
        )
    }

    fun record(
        payee: String,
        now: Long,
    ) {
        val key = keyFor(payee)
        var log = logs[key]
        if (log == null) {
            if (scope == RateLimitScope.PER_COUNTERPARTY && logs.size >= keyLimit) {
                logs.values.removeAll { !isActive(it, now) }
                if (logs.size >= keyLimit) return
            }
            log = ArrayDeque()
            logs[key] = log
        }
        log.addLast(now)
        while (log.isNotEmpty() && now - log.first() > longestMs) log.removeFirst()
        while (log.size > maxLog) log.removeFirst()
        if (log.isEmpty()) logs.remove(key)
    }

    private companion object {
        const val RULE = "rate-limit"
        const val MILLIS = 1000L
        const val SECONDS_PER_MINUTE = 60L
        const val DEFAULT_KEY_LIMIT = 1024L
    }
}
