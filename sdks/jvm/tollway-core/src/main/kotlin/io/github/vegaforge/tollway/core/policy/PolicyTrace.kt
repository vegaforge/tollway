package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.Amounts
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.receipt.Timestamps
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.math.BigInteger
import java.time.Instant

/** A payment the engine is asked to allow or block. [amount] is in the asset's smallest unit. */
public data class PaymentIntent
    @JvmOverloads
    constructor(
        val payee: String,
        val resource: String,
        val amount: BigInteger,
        val asset: String,
        val model: SettlementModel = SettlementModel.X402,
    ) {
        init {
            if (amount.signum() < 0) throw TollwayException(TollwayErrorCode.INVALID_AMOUNT, "invalid amount: $amount")
        }

        /** The intent as the trace carries it. */
        public fun toJson(): JsonObject =
            buildJsonObject {
                put("payee", payee)
                put("resource", resource)
                put("amount", Amounts.format(amount))
                put("asset", asset)
                put("model", model.wire)
            }

        public companion object {
            /** Builds an intent from an amount string, refusing anything but `[0-9]+`. */
            @JvmStatic
            @JvmOverloads
            public fun of(
                payee: String,
                resource: String,
                amount: String,
                asset: String,
                model: SettlementModel = SettlementModel.X402,
            ): PaymentIntent = PaymentIntent(payee, resource, Amounts.parse(amount), asset, model)
        }
    }

/** How one rule came out. */
public enum class PolicyOutcome(
    public val wire: String,
) {
    PASS("pass"),
    FAIL("fail"),
    NOT_APPLICABLE("not-applicable"),
    ;

    override fun toString(): String = wire
}

/** The window a trace entry measured. */
public sealed interface TraceWindow {
    /** The window as the trace carries it. */
    public fun toJson(): JsonObject

    /** A UTC calendar day, `YYYY-MM-DD`. */
    public data class UtcDay(
        val day: String,
    ) : TraceWindow {
        override fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", "utc-day")
                put("day", day)
            }
    }

    /** A calendar day in [timezone]. */
    public data class CalendarDay(
        val day: String,
        val timezone: String,
    ) : TraceWindow {
        override fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", "calendar-day")
                put("day", day)
                put("timezone", timezone)
            }
    }

    /** A calendar week in [timezone] starting on [weekStart]. */
    public data class CalendarWeek(
        val weekStart: String,
        val timezone: String,
    ) : TraceWindow {
        override fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", "calendar-week")
                put("weekStart", weekStart)
                put("timezone", timezone)
            }
    }

    /** A calendar month, `YYYY-MM`, in [timezone]. */
    public data class CalendarMonth(
        val month: String,
        val timezone: String,
    ) : TraceWindow {
        override fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", "calendar-month")
                put("month", month)
                put("timezone", timezone)
            }
    }

    /** A sliding window of [seconds]. */
    public data class Sliding(
        val seconds: Long,
    ) : TraceWindow {
        override fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", "sliding")
                put("seconds", seconds)
            }
    }

    /** Never resets. */
    public data object Lifetime : TraceWindow {
        override fun toJson(): JsonObject = buildJsonObject { put("kind", "lifetime") }
    }
}

/** One rule's result. `limit`, `current` and `projected` are `null` when the rule did not measure. */
public data class PolicyTraceEntry(
    val id: String,
    val rule: String,
    val configured: Boolean,
    val outcome: PolicyOutcome,
    val limit: BigInteger?,
    val current: BigInteger?,
    val projected: BigInteger?,
    val window: TraceWindow?,
    val detail: String,
) {
    /** The entry as the trace carries it. */
    public fun toJson(): JsonObject =
        buildJsonObject {
            put("id", id)
            put("rule", rule)
            put("configured", configured)
            put("outcome", outcome.wire)
            put("limit", number(limit))
            put("current", number(current))
            put("projected", number(projected))
            put("window", window?.toJson() ?: JsonNull)
            put("detail", detail)
        }

    private fun number(value: BigInteger?): JsonElement = value?.let { JsonPrimitive(it.toString()) } ?: JsonNull

    internal companion object {
        fun notApplicable(
            id: String,
            rule: String,
            configured: Boolean,
            detail: String,
        ): PolicyTraceEntry = PolicyTraceEntry(id, rule, configured, PolicyOutcome.NOT_APPLICABLE, null, null, null, null, detail)
    }
}

/** Every rule's result for one intent, in rule order. */
public data class PolicyTrace(
    val mode: PolicyMode,
    val evaluatedAt: Instant,
    val intent: PaymentIntent,
    val allowed: Boolean,
    val wouldBlock: Boolean,
    val blockedBy: String?,
    val entries: List<PolicyTraceEntry>,
) {
    /** The trace format version. */
    val version: Int get() = VERSION

    /** The first failing entry, which decides the block. */
    public fun firstFailure(): PolicyTraceEntry? = entries.firstOrNull { it.outcome == PolicyOutcome.FAIL }

    /** The trace as JSON, as the TypeScript engine writes it. */
    public fun toJson(): JsonObject =
        buildJsonObject {
            put("version", VERSION)
            put("mode", mode.wire)
            put("evaluatedAt", Timestamps.format(evaluatedAt))
            put("intent", intent.toJson())
            put("allowed", allowed)
            put("wouldBlock", wouldBlock)
            put("blockedBy", blockedBy?.let { JsonPrimitive(it) } ?: JsonNull)
            put("entries", kotlinx.serialization.json.JsonArray(entries.map { it.toJson() }))
        }

    public companion object {
        /** The trace format version. */
        public const val VERSION: Int = 1
    }
}

/** Allowed, or blocked by [rule] with [detail]. */
public data class PolicyDecision(
    val allowed: Boolean,
    val rule: String? = null,
    val detail: String? = null,
) {
    /** `{"allowed": true}` or `{"allowed": false, "rule": ..., "detail": ...}`. */
    public fun toJson(): JsonObject =
        buildJsonObject {
            put("allowed", allowed)
            if (!allowed) {
                put("rule", rule)
                put("detail", detail)
            }
        }
}
