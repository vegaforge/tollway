package io.github.vegaforge.tollway.core.policy

import java.math.BigInteger
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset

/**
 * The spend a [PolicyEngine] has recorded: calendar and rolling budgets,
 * per-service and per-resource caps, and the anomaly samples. Not
 * thread-safe on its own; the engine's lock guards every call.
 */
@Suppress("TooManyFunctions")
internal class SpendLedgers(
    private val policy: Policy,
    private val clock: Clock,
) {
    val budgets: Budgets = policy.budgets ?: Budgets()
    val zone: String = budgets.timezone ?: UTC
    val weekStart: WeekStart = budgets.weekStartsOn ?: WeekStart.MONDAY
    var day: String = utcDate(clock.millis())
    val daily = PeriodSpendLedger { CalendarPeriods.id(CalendarPeriods.Kind.DAY, it, zone) }
    val weekly = PeriodSpendLedger { CalendarPeriods.id(CalendarPeriods.Kind.WEEK, it, zone, weekStart) }
    val monthly = PeriodSpendLedger { CalendarPeriods.id(CalendarPeriods.Kind.MONTH, it, zone) }
    val rollingBudget = HashMap<String, RollingSum>()
    val totalSpend = HashMap<String, BigInteger>()
    val serviceSpend = HashMap<String, BigInteger>()
    val serviceDaily = HashMap<String, BigInteger>()
    val serviceWindow = HashMap<String, RollingSum>()
    val resourceSpend = HashMap<String, BigInteger>()
    val resourceDaily = HashMap<String, BigInteger>()
    val resourceWindow = HashMap<String, RollingSum>()
    val anomalySamples = ArrayList<Sample>()
    val adaptive = HashMap<String, AdaptiveState>()

    class Sample(
        val amount: BigInteger,
        val asset: String,
        val at: Long,
    )

    class AdaptiveState(
        var bucketStart: Long,
    ) {
        var bucketSpend: BigInteger = BigInteger.ZERO
        var baseline: BigInteger? = null
        var deviation: BigInteger = BigInteger.ZERO
        var samples: Long = 0
    }

    fun serviceKey(intent: PaymentIntent): String = "${intent.payee}:${intent.asset}"

    fun adaptiveKey(
        config: AdaptiveAnomaly,
        intent: PaymentIntent,
    ): String = if ((config.scope ?: AdaptiveScope.ASSET) == AdaptiveScope.ASSET) intent.asset else "${intent.asset}:${intent.payee}"

    fun matchResources(resource: String): List<Pair<String, ResourceCaps>> {
        val exact = policy.perResource[resource]?.let { listOf(resource to it) } ?: emptyList()
        val prefixes =
            policy.perResource.entries
                .filter { (key, entry) -> key != resource && entry.match == ResourceMatch.PREFIX && resource.startsWith(key) }
                .map { it.key to it.value }
                .sortedByDescending { it.first.length }
        return exact + prefixes
    }

    fun resetDailyIfNeeded(now: Long) {
        val today = utcDate(now)
        if (today != day) {
            serviceDaily.clear()
            resourceDaily.clear()
            day = today
        }
    }

    fun pruneWindow(now: Long) {
        anomalySamples.removeAll { it.at < now - WINDOW_MS }
    }

    fun pruneRolling(now: Long) {
        for (map in listOf(rollingBudget, serviceWindow, resourceWindow)) {
            map.values.removeAll { it.prune(now) }
        }
    }

    fun rollAdaptive(now: Long) {
        val config = policy.anomaly?.adaptive ?: return
        val bucketStart = Math.floorDiv(now, WINDOW_MS) * WINDOW_MS
        for (state in adaptive.values) {
            while (state.bucketStart < bucketStart) {
                train(state, state.bucketSpend, config)
                state.bucketStart += WINDOW_MS
                state.bucketSpend = BigInteger.ZERO
            }
        }
    }

    fun train(
        state: AdaptiveState,
        sample: BigInteger,
        config: AdaptiveAnomaly,
    ) {
        val fixed = sample * FIXED_SCALE
        val baseline = state.baseline
        if (baseline == null) {
            state.baseline = fixed
            state.deviation = BigInteger.ZERO
            state.samples = 1
            return
        }
        val alphaNum = config.smoothing.numerator
        val alphaDen = config.smoothing.denominator
        val delta = fixed - baseline
        var change = delta * alphaNum / alphaDen
        val growth = config.maxBaselineGrowthPerMinute?.let { it * FIXED_SCALE }
        if (growth != null && change > growth) change = growth
        state.baseline = baseline + change
        state.deviation += (delta.abs() - state.deviation) * alphaNum / alphaDen
        state.samples += 1
    }

    fun addTo(
        map: HashMap<String, BigInteger>,
        key: String,
        amount: BigInteger,
    ): () -> Unit {
        map.merge(key, amount, BigInteger::add)
        return { map.merge(key, amount.negate(), BigInteger::add) }
    }

    fun addToDaily(
        map: HashMap<String, BigInteger>,
        key: String,
        amount: BigInteger,
    ): () -> Unit {
        val restore = addTo(map, key, amount)
        val recordedDay = day
        return { if (day == recordedDay) restore() }
    }

    fun addToRolling(
        accumulator: RollingSum,
        at: Long,
        amount: BigInteger,
    ): () -> Unit {
        accumulator.add(at, amount)
        return {
            val bucketEnd = (Math.floorDiv(at, accumulator.bucketMs) + 1) * accumulator.bucketMs
            if (clock.millis() < bucketEnd + accumulator.windowMs) accumulator.add(at, amount.negate())
        }
    }

    fun rolling(
        map: HashMap<String, RollingSum>,
        key: String,
        windowSeconds: Long,
    ): RollingSum = map.getOrPut(key) { RollingSum(windowSeconds * MILLIS) }

    /** Adds [intent] to every ledger and returns the step that takes it back out. */
    fun applyRecord(
        intent: PaymentIntent,
        now: Long,
    ): () -> Unit {
        val undos = ArrayList<() -> Unit>()
        applyLedgers(intent, now, undos)
        return { undos.asReversed().forEach { it() } }
    }

    /** Adds [intent] to every ledger, appending to [undos] the steps that take it back out. */
    fun applyLedgers(
        intent: PaymentIntent,
        now: Long,
        undos: MutableList<() -> Unit> = ArrayList(),
    ) {
        resetDailyIfNeeded(now)
        val amount = intent.amount
        val asset = intent.asset
        for (ledger in listOf(daily, weekly, monthly)) {
            val period = ledger.period(now)
            ledger.add(now, asset, amount)
            undos += { ledger.addInPeriod(period, asset, amount.negate()) }
        }
        budgets.rolling?.let { undos += addToRolling(rolling(rollingBudget, asset, it.windowSeconds), now, amount) }
        undos += addTo(totalSpend, asset, amount)
        val serviceKey = serviceKey(intent)
        undos += addTo(serviceSpend, serviceKey, amount)
        val service = policy.perService[intent.payee]
        if (service?.dailyCap != null) undos += addToDaily(serviceDaily, serviceKey, amount)
        service?.window?.let { undos += addToRolling(rolling(serviceWindow, serviceKey, it.windowSeconds), now, amount) }
        for ((key, entry) in matchResources(intent.resource)) {
            val resourceKey = "$key:$asset"
            if (entry.cap != null) undos += addTo(resourceSpend, resourceKey, amount)
            if (entry.dailyCap != null) undos += addToDaily(resourceDaily, resourceKey, amount)
            entry.window?.let { undos += addToRolling(rolling(resourceWindow, resourceKey, it.windowSeconds), now, amount) }
        }
        rollAdaptive(now)
        policy.anomaly?.adaptive?.let { config ->
            val bucketStart = Math.floorDiv(now, WINDOW_MS) * WINDOW_MS
            val state = adaptive.getOrPut(adaptiveKey(config, intent)) { AdaptiveState(bucketStart) }
            state.bucketSpend += amount
            undos += { if (state.bucketStart == bucketStart) state.bucketSpend -= amount }
        }
        val sample = Sample(amount, asset, now)
        anomalySamples += sample
        undos += { anomalySamples.removeIf { it === sample } }
    }

    fun spendCeilings(
        payee: String,
        asset: String,
    ): List<Triple<String, BigInteger, BigInteger>> {
        val now = clock.millis()
        resetDailyIfNeeded(now)
        val out = ArrayList<Triple<String, BigInteger, BigInteger>>()
        budgets.daily?.let { out += Triple("budget-daily", it, daily.spent(now, asset)) }
        budgets.weekly?.let { out += Triple("budget-weekly", it, weekly.spent(now, asset)) }
        budgets.monthly?.let { out += Triple("budget-monthly", it, monthly.spent(now, asset)) }
        budgets.rolling?.let { out += Triple("budget-rolling", it.cap, rollingBudget[asset]?.sum(now) ?: BigInteger.ZERO) }
        budgets.total?.let { out += Triple("budget-total", it, totalSpend[asset] ?: BigInteger.ZERO) }
        val service = policy.perService[payee]
        val key = "$payee:$asset"
        service?.cap?.let { out += Triple("per-service", it, serviceSpend[key] ?: BigInteger.ZERO) }
        service?.dailyCap?.let { out += Triple("per-service-daily", it, serviceDaily[key] ?: BigInteger.ZERO) }
        service?.window?.let { out += Triple("per-service-window", it.cap, serviceWindow[key]?.sum(now) ?: BigInteger.ZERO) }
        return out
    }

    /** Drops expired per-day, minute and rolling state as of [now]. */
    fun refresh(now: Long) {
        resetDailyIfNeeded(now)
        pruneWindow(now)
        pruneRolling(now)
    }

    /** Spend on [asset] in the minute before [now]. */
    fun minuteSpend(
        asset: String,
        now: Long,
    ): BigInteger =
        anomalySamples
            .filter { it.at >= now - WINDOW_MS && it.asset == asset }
            .fold(BigInteger.ZERO) { acc, s -> acc + s.amount }

    companion object {
        const val UTC = "UTC"
        const val WINDOW_MS = 60_000L
        const val MILLIS = 1000L
        val FIXED_SCALE: BigInteger = BigInteger.valueOf(1_000_000)

        fun utcDate(epochMillis: Long): String =
            Instant
                .ofEpochMilli(epochMillis)
                .atOffset(ZoneOffset.UTC)
                .toLocalDate()
                .toString()
    }
}
