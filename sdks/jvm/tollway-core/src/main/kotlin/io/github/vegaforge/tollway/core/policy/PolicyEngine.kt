package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import java.math.BigInteger
import java.time.Clock
import java.time.Duration
import java.time.Instant
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/** Room left under the tightest spend ceiling, or `null` [headroom] when nothing limits it. */
public data class PolicyHeadroom(
    val asset: String,
    val payee: String,
    val headroom: BigInteger?,
    val limitedBy: String?,
)

/** Whether a channel deposit fits `minChannelDeposit` and every spend ceiling. */
public data class ChannelOpenDecision(
    val allowed: Boolean,
    val wouldBlock: Boolean,
    val rule: String?,
    val detail: String,
)

/** A live budget hold. Pass it to [PolicyEngine.commit] or [PolicyEngine.release]. */
public data class PolicyReservation(
    val id: String,
    val expiresAt: Instant,
)

/** The trace for a [PolicyEngine.reserve] call, and the hold when the payment was allowed. */
public data class PolicyReservationAttempt(
    val trace: PolicyTrace,
    val reservation: PolicyReservation?,
)

/**
 * Evaluates spend rules, calendar and rolling budgets, rate limits and anomaly
 * stops, after packages/core/src/policy.ts. It does no I/O: time comes from the
 * injected [Clock] and state lives in memory.
 *
 * Every public method holds one lock, so [reserve] checks a budget and holds
 * the spend as one step: concurrent payments cannot both pass a budget that
 * fits only one of them.
 */
@Suppress("TooManyFunctions")
public class PolicyEngine
    @JvmOverloads
    constructor(
        public val policy: Policy,
        private val clock: Clock = Clock.systemUTC(),
        private val reservationTtl: Duration = DEFAULT_RESERVATION_TTL,
    ) {
        private val lock = ReentrantLock()
        public val mode: PolicyMode = policy.mode ?: PolicyMode.ENFORCE
        private val budgets: Budgets = policy.budgets ?: Budgets()
        private val zone: String = budgets.timezone ?: SpendLedgers.UTC
        private val ledgers = SpendLedgers(policy, clock)
        private val rateLimiter: RateLimiter? = policy.rateLimit?.let(::RateLimiter)?.takeIf { it.enabled }
        private var reservationCount = 0L
        private val reservations = HashMap<String, ReservationRecord>()
        private val held = LinkedHashSet<String>()

        init {
            require(!reservationTtl.isNegative && !reservationTtl.isZero) { "reservationTtl must be positive" }
        }

        private enum class ReservationState { HELD, COMMITTED, RELEASED, EXPIRED }

        private class ReservationRecord(
            val intent: PaymentIntent,
            val deadline: Long,
            var undo: () -> Unit,
            var state: ReservationState,
        )

        // ---- public API --------------------------------------------------------------------------

        /** Evaluates every rule in order and returns the full trace. Records nothing. */
        public fun evaluate(intent: PaymentIntent): PolicyTrace = lock.withLock { evaluateLocked(intent) }

        /** The decision [evaluate] implies. */
        public fun decide(intent: PaymentIntent): PolicyDecision = lock.withLock { decision(evaluateLocked(intent)) }

        /** Counts one attempt toward an attempts-based rate limit. */
        public fun recordAttempt(intent: PaymentIntent): Unit = lock.withLock { recordAttemptLocked(intent) }

        /** Evaluates and, when allowed, counts the attempt, as one step. */
        public fun admit(intent: PaymentIntent): PolicyTrace =
            lock.withLock {
                evaluateLocked(intent).also { if (it.allowed) recordAttemptLocked(intent) }
            }

        /** Records a settled payment in every ledger and the settlement rate limit. */
        public fun record(intent: PaymentIntent): Unit =
            lock.withLock {
                val now = clock.millis()
                ledgers.applyLedgers(intent, now)
                if (rateLimiter?.count == RateLimitCount.SETTLEMENTS) rateLimiter.record(intent.payee, now)
                ledgers.refresh(now)
            }

        /**
         * Evaluates, counts an attempt and holds the spend until [commit] or
         * [release], as one step. A hold left alone expires after the TTL and
         * returns its spend.
         */
        public fun reserve(intent: PaymentIntent): PolicyReservationAttempt =
            lock.withLock {
                val trace = evaluateLocked(intent)
                if (!trace.allowed) return@withLock PolicyReservationAttempt(trace, null)
                recordAttemptLocked(intent)
                val now = clock.millis()
                reservationCount += 1
                val id = "reservation-$reservationCount"
                val deadline = now + reservationTtl.toMillis()
                reservations[id] = ReservationRecord(intent, deadline, ledgers.applyRecord(intent, now), ReservationState.HELD)
                held += id
                PolicyReservationAttempt(trace, PolicyReservation(id, Instant.ofEpochMilli(deadline)))
            }

        /**
         * Makes a reservation's spend final. Committing twice is a no-op; a
         * released reservation cannot be committed; an expired one is
         * recorded again.
         */
        public fun commit(reservation: PolicyReservation): Unit =
            lock.withLock {
                val record = known(reservation)
                when (record.state) {
                    ReservationState.COMMITTED -> return@withLock
                    ReservationState.RELEASED -> throw reservationError("${reservation.id} was released, so it cannot be committed")
                    ReservationState.HELD -> held -= reservation.id
                    ReservationState.EXPIRED -> record.undo = ledgers.applyRecord(record.intent, clock.millis())
                }
                record.state = ReservationState.COMMITTED
                if (rateLimiter?.count == RateLimitCount.SETTLEMENTS) rateLimiter.record(record.intent.payee, clock.millis())
            }

        /** Returns a held reservation's spend. Releasing twice, or after expiry, is a no-op. */
        public fun release(reservation: PolicyReservation): Unit =
            lock.withLock {
                val record = known(reservation)
                if (record.state == ReservationState.COMMITTED) {
                    throw reservationError("${reservation.id} was committed, so its spend is final")
                }
                if (record.state != ReservationState.HELD) return@withLock
                held -= reservation.id
                record.undo()
                record.state = ReservationState.RELEASED
            }

        /** Room left under the tightest ceiling for [asset] paid to [payee]. */
        public fun headroom(
            asset: String,
            payee: String,
        ): PolicyHeadroom =
            lock.withLock {
                val tightest =
                    ledgers
                        .spendCeilings(payee, asset)
                        .map { (rule, limit, spent) -> rule to (limit - spent).max(BigInteger.ZERO) }
                        .minByOrNull { it.second }
                PolicyHeadroom(asset, payee, tightest?.second, tightest?.first)
            }

        /** Checks a channel deposit against `minChannelDeposit` and every ceiling's headroom. */
        public fun evaluateChannelOpen(
            payee: String,
            asset: String,
            deposit: BigInteger,
        ): ChannelOpenDecision =
            lock.withLock {
                val failures = ArrayList<Pair<String, String>>()
                val minimum = policy.perModel[SettlementModel.MPP_CHANNEL]?.minChannelDeposit
                if (minimum != null && deposit < minimum) {
                    failures += "min-channel-deposit" to "deposit $deposit is below minimum channel deposit $minimum"
                }
                for ((rule, limit, spent) in ledgers.spendCeilings(payee, asset)) {
                    val left = (limit - spent).max(BigInteger.ZERO)
                    if (deposit > left) failures += rule to "deposit $deposit exceeds the $rule headroom of $left"
                }
                val first = failures.firstOrNull()
                if (first == null) {
                    ChannelOpenDecision(true, false, null, "deposit $deposit is within policy")
                } else {
                    ChannelOpenDecision(mode == PolicyMode.DRY_RUN, true, first.first, first.second)
                }
            }

        // ---- evaluation --------------------------------------------------------------------------

        private fun decision(trace: PolicyTrace): PolicyDecision {
            if (trace.allowed) return PolicyDecision(true)
            val failing = trace.firstFailure() ?: return PolicyDecision(true)
            return PolicyDecision(false, failing.rule, failing.detail)
        }

        private fun evaluateLocked(intent: PaymentIntent): PolicyTrace {
            val now = clock.millis()
            ledgers.refresh(now)
            expireReservations(now)
            ledgers.rollAdaptive(now)
            val amount = intent.amount
            val entries =
                listOf(
                    perModelDisabled(intent),
                    minChannelDeposit(intent),
                    budgetDaily(intent, amount, now),
                    budgetCalendar("budget-weekly", "weekly budget", budgets.weekly, ledgers.weekly, intent, now) {
                        TraceWindow.CalendarWeek(CalendarPeriods.date(it), zone)
                    },
                    budgetCalendar("budget-monthly", "monthly budget", budgets.monthly, ledgers.monthly, intent, now) {
                        TraceWindow.CalendarMonth(CalendarPeriods.date(it), zone)
                    },
                    budgetRolling(intent, now),
                    ceiling(
                        "budget-total",
                        "total budget",
                        "for ${intent.asset}",
                        budgets.total,
                        budgets.total != null,
                        ledgers.totalSpend[intent.asset],
                        amount,
                        TraceWindow.Lifetime,
                    ),
                    perService(intent),
                    perServiceDaily(intent),
                    perServiceWindow(intent, now),
                    perResource(ResourceRule.CAP, intent, now),
                    perResource(ResourceRule.DAILY, intent, now),
                    perResource(ResourceRule.WINDOW, intent, now),
                    rateLimiter?.evaluate(intent.payee, now)
                        ?: PolicyTraceEntry.notApplicable("rate-limit", "rate-limit", false, "policy sets no rate limit"),
                    anomaly(intent, now),
                    adaptiveAnomaly(intent),
                )
            val firstFail = entries.firstOrNull { it.outcome == PolicyOutcome.FAIL }
            return PolicyTrace(
                mode = mode,
                evaluatedAt = Instant.ofEpochMilli(now),
                intent = intent,
                allowed = mode == PolicyMode.DRY_RUN || firstFail == null,
                wouldBlock = firstFail != null,
                blockedBy = firstFail?.id,
                entries = entries,
            )
        }

        private fun perModelDisabled(intent: PaymentIntent): PolicyTraceEntry {
            val id = "per-model-disabled"
            val configured = policy.perModel.values.any { it.enabled != null }
            val enabled =
                policy.perModel[intent.model]?.enabled
                    ?: return PolicyTraceEntry.notApplicable(
                        id,
                        id,
                        configured,
                        "policy does not enable or disable settlement model ${intent.model}",
                    )
            return PolicyTraceEntry(
                id,
                id,
                configured,
                if (enabled) PolicyOutcome.PASS else PolicyOutcome.FAIL,
                null,
                null,
                null,
                null,
                "settlement model ${intent.model} is ${if (enabled) "enabled" else "disabled"} by policy",
            )
        }

        private fun minChannelDeposit(intent: PaymentIntent): PolicyTraceEntry =
            PolicyTraceEntry.notApplicable(
                "min-channel-deposit",
                "min-channel-deposit",
                policy.perModel.values.any { it.minChannelDeposit != null },
                if (intent.model == SettlementModel.MPP_CHANNEL) {
                    "minimum channel deposit is checked when a channel opens, not per payment"
                } else {
                    "minimum channel deposit does not apply to ${intent.model}"
                },
            )

        private fun budgetDaily(
            intent: PaymentIntent,
            amount: BigInteger,
            now: Long,
        ): PolicyTraceEntry {
            val date = CalendarPeriods.date(ledgers.daily.period(now))
            val window = budgets.timezone?.let { TraceWindow.CalendarDay(date, it) } ?: TraceWindow.UtcDay(date)
            return ceiling(
                "budget-daily",
                "daily budget",
                "for ${intent.asset}",
                budgets.daily,
                budgets.daily != null,
                ledgers.daily.spent(now, intent.asset),
                amount,
                window,
            )
        }

        @Suppress("LongParameterList") // Mirrors the TypeScript evaluator; each argument is one trace field.
        private fun budgetCalendar(
            id: String,
            name: String,
            limit: BigInteger?,
            ledger: PeriodSpendLedger,
            intent: PaymentIntent,
            now: Long,
            window: (String) -> TraceWindow,
        ): PolicyTraceEntry =
            ceiling(
                id,
                name,
                "for ${intent.asset}",
                limit,
                limit != null,
                ledger.spent(now, intent.asset),
                intent.amount,
                window(ledger.period(now)),
            )

        private fun budgetRolling(
            intent: PaymentIntent,
            now: Long,
        ): PolicyTraceEntry {
            val config =
                budgets.rolling
                    ?: return PolicyTraceEntry.notApplicable(
                        "budget-rolling",
                        "budget",
                        false,
                        "policy sets no rolling budget for ${intent.asset}",
                    )
            return ceiling(
                "budget-rolling",
                "${config.windowSeconds}s rolling budget",
                "for ${intent.asset}",
                config.cap,
                true,
                ledgers.rollingBudget[intent.asset]?.sum(now),
                intent.amount,
                TraceWindow.Sliding(config.windowSeconds),
            )
        }

        private fun perService(intent: PaymentIntent): PolicyTraceEntry =
            ceiling(
                "per-service",
                "per-service cap",
                "for ${intent.payee}",
                policy.perService[intent.payee]?.cap,
                policy.perService.values.any { it.cap != null },
                ledgers.serviceSpend[ledgers.serviceKey(intent)],
                intent.amount,
                TraceWindow.Lifetime,
            )

        private fun perServiceDaily(intent: PaymentIntent): PolicyTraceEntry =
            ceiling(
                "per-service-daily",
                "per-service daily cap",
                "for ${intent.payee}",
                policy.perService[intent.payee]?.dailyCap,
                policy.perService.values.any { it.dailyCap != null },
                ledgers.serviceDaily[ledgers.serviceKey(intent)],
                intent.amount,
                TraceWindow.UtcDay(ledgers.day),
            )

        private fun perServiceWindow(
            intent: PaymentIntent,
            now: Long,
        ): PolicyTraceEntry {
            val id = "per-service-window"
            val config =
                policy.perService[intent.payee]?.window
                    ?: return PolicyTraceEntry.notApplicable(
                        id,
                        id,
                        policy.perService.values.any { it.window != null },
                        "policy sets no per-service rolling window cap",
                    )
            return ceiling(
                id,
                "per-service ${config.windowSeconds}s rolling cap",
                "for ${intent.payee}",
                config.cap,
                true,
                ledgers.serviceWindow[ledgers.serviceKey(intent)]?.sum(now),
                intent.amount,
                TraceWindow.Sliding(config.windowSeconds),
            )
        }

        private enum class ResourceRule(
            val id: String,
            val label: String,
        ) {
            CAP("per-resource", "per-resource cap"),
            DAILY("per-resource-daily", "per-resource daily cap"),
            WINDOW("per-resource-window", "per-resource rolling cap"),
        }

        private fun perResource(
            rule: ResourceRule,
            intent: PaymentIntent,
            now: Long,
        ): PolicyTraceEntry {
            if (policy.perResource.isEmpty()) {
                return PolicyTraceEntry.notApplicable(rule.id, rule.id, false, "policy sets no ${rule.label}")
            }
            val evaluated =
                ledgers.matchResources(intent.resource).map { (key, entry) ->
                    resourceEntry(rule, key, entry, intent, now)
                }
            evaluated.firstOrNull { it.outcome == PolicyOutcome.FAIL }?.let { return it }
            val tightest =
                evaluated
                    .filter { it.outcome == PolicyOutcome.PASS }
                    .minByOrNull { (it.limit ?: BigInteger.ZERO) - (it.projected ?: BigInteger.ZERO) }
            return tightest
                ?: evaluated.firstOrNull()
                ?: PolicyTraceEntry.notApplicable(
                    rule.id,
                    rule.id,
                    true,
                    "no perResource entry matches resource ${intent.resource}",
                )
        }

        private fun resourceEntry(
            rule: ResourceRule,
            key: String,
            entry: ResourceCaps,
            intent: PaymentIntent,
            now: Long,
        ): PolicyTraceEntry {
            val stateKey = "$key:${intent.asset}"
            return when (rule) {
                ResourceRule.CAP -> {
                    ceiling(
                        rule.id,
                        rule.label,
                        "for $key",
                        entry.cap,
                        true,
                        ledgers.resourceSpend[stateKey],
                        intent.amount,
                        TraceWindow.Lifetime,
                    )
                }

                ResourceRule.DAILY -> {
                    ceiling(
                        rule.id,
                        rule.label,
                        "for $key",
                        entry.dailyCap,
                        true,
                        ledgers.resourceDaily[stateKey],
                        intent.amount,
                        TraceWindow.UtcDay(ledgers.day),
                    )
                }

                ResourceRule.WINDOW -> {
                    val window =
                        entry.window
                            ?: return PolicyTraceEntry.notApplicable(
                                rule.id,
                                rule.id,
                                true,
                                "perResource entry for $key sets no rolling window",
                            )
                    ceiling(
                        rule.id,
                        "per-resource ${window.windowSeconds}s rolling cap",
                        "for $key",
                        window.cap,
                        true,
                        ledgers.resourceWindow[stateKey]?.sum(now),
                        intent.amount,
                        TraceWindow.Sliding(window.windowSeconds),
                    )
                }
            }
        }

        private fun anomaly(
            intent: PaymentIntent,
            now: Long,
        ): PolicyTraceEntry {
            val limit =
                policy.anomaly?.maxSpendPerMinute
                    ?: return PolicyTraceEntry.notApplicable("anomaly", "anomaly", false, "policy sets no anomaly stop")
            val current = ledgers.minuteSpend(intent.asset, now)
            val projected = current + intent.amount
            val fails = projected > limit
            return PolicyTraceEntry(
                "anomaly",
                "anomaly",
                true,
                if (fails) PolicyOutcome.FAIL else PolicyOutcome.PASS,
                limit,
                current,
                projected,
                TraceWindow.Sliding(WINDOW_MS / MILLIS),
                if (fails) {
                    "anomaly stop: projected minute spend $projected exceeds max $limit"
                } else {
                    "anomaly stop: projected minute spend $projected within max $limit"
                },
            )
        }

        private fun adaptiveAnomaly(intent: PaymentIntent): PolicyTraceEntry {
            val id = "anomaly-adaptive"
            val config =
                policy.anomaly?.adaptive
                    ?: return PolicyTraceEntry.notApplicable(id, id, false, "policy sets no adaptive anomaly detector")
            val state = ledgers.adaptive[ledgers.adaptiveKey(config, intent)]
            val samples = state?.samples ?: 0
            val baseline = state?.baseline ?: BigInteger.ZERO
            val deviation = state?.deviation ?: BigInteger.ZERO
            val observed = (state?.bucketSpend ?: BigInteger.ZERO) + intent.amount
            val threshold = baseline + deviation * config.sensitivity.numerator / config.sensitivity.denominator
            val warm = samples >= config.warmupPeriods
            val fails = warm && observed * FIXED_SCALE > threshold
            val thresholdFloor = threshold / FIXED_SCALE
            val baselineFloor = baseline / FIXED_SCALE
            val detail =
                when {
                    fails -> "adaptive anomaly stop: observed rate $observed exceeds threshold $thresholdFloor (baseline $baselineFloor)"
                    !warm -> "adaptive anomaly warm-up: $samples of ${config.warmupPeriods} completed periods"
                    else -> "adaptive anomaly stop: observed rate $observed within threshold $thresholdFloor (baseline $baselineFloor)"
                }
            return PolicyTraceEntry(
                id,
                id,
                true,
                if (fails) PolicyOutcome.FAIL else PolicyOutcome.PASS,
                thresholdFloor,
                baselineFloor,
                observed,
                TraceWindow.Sliding(WINDOW_MS / MILLIS),
                detail,
            )
        }

        // ---- state -------------------------------------------------------------------------------

        private fun recordAttemptLocked(intent: PaymentIntent) {
            if (rateLimiter?.count == RateLimitCount.ATTEMPTS) rateLimiter.record(intent.payee, clock.millis())
        }

        private fun known(reservation: PolicyReservation): ReservationRecord =
            reservations[reservation.id] ?: throw reservationError("${reservation.id} was not issued by this engine")

        private fun reservationError(what: String): TollwayException =
            TollwayException(TollwayErrorCode.POLICY_RESERVATION, "policy reservation $what")

        private fun expireReservations(now: Long) {
            val due = held.filter { id -> reservations[id]?.let { it.deadline <= now } ?: false }
            for (id in due) {
                held -= id
                val record = reservations.getValue(id)
                record.undo()
                record.state = ReservationState.EXPIRED
            }
        }

        public companion object {
            /** How long a hold lives before it returns its spend: five minutes. */
            @JvmField
            public val DEFAULT_RESERVATION_TTL: Duration = Duration.ofMinutes(5)

            private const val WINDOW_MS = SpendLedgers.WINDOW_MS
            private const val MILLIS = SpendLedgers.MILLIS
            private val FIXED_SCALE: BigInteger = SpendLedgers.FIXED_SCALE

            /** Parses and validates [json], then builds an engine on the system clock. */
            @JvmStatic
            public fun fromJson(json: String): PolicyEngine = PolicyEngine(Policy.parse(json))

            private fun ruleOf(id: String): String = if (id.startsWith("budget-")) "budget" else id

            @Suppress("LongParameterList") // One argument per trace field, as in policy.ts spendCeiling.
            private fun ceiling(
                id: String,
                name: String,
                subject: String,
                limit: BigInteger?,
                configured: Boolean,
                current: BigInteger?,
                amount: BigInteger,
                window: TraceWindow,
            ): PolicyTraceEntry {
                if (limit == null) return PolicyTraceEntry.notApplicable(id, ruleOf(id), configured, "policy sets no $name $subject")
                val spent = current ?: BigInteger.ZERO
                val projected = spent + amount
                val fails = projected > limit
                return PolicyTraceEntry(
                    id,
                    ruleOf(id),
                    configured,
                    if (fails) PolicyOutcome.FAIL else PolicyOutcome.PASS,
                    limit,
                    spent,
                    projected,
                    window,
                    if (fails) "$name exceeded $subject: $projected > $limit" else "$name $subject: $projected <= $limit",
                )
            }
        }
    }
