package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonElement
import java.math.BigInteger

/** `enforce` blocks a payment when a rule fails; `dry-run` only marks the would-be block. */
public enum class PolicyMode(
    public val wire: String,
) {
    ENFORCE("enforce"),
    DRY_RUN("dry-run"),
    ;

    override fun toString(): String = wire
}

/** First day of a `weekly` budget's week. */
public enum class WeekStart(
    public val wire: String,
) {
    MONDAY("monday"),
    SUNDAY("sunday"),
    ;

    override fun toString(): String = wire
}

/** A sliding-window cap: at most [cap] inside any [windowSeconds] window. */
public data class WindowCap(
    val windowSeconds: Long,
    val cap: BigInteger,
)

/** Calendar, rolling and lifetime budgets, each per asset. */
public data class Budgets(
    val daily: BigInteger? = null,
    val weekly: BigInteger? = null,
    val monthly: BigInteger? = null,
    val rolling: WindowCap? = null,
    val warningThresholdsBps: List<Int>? = null,
    /** IANA zone for calendar periods; `null` means UTC. */
    val timezone: String? = null,
    val weekStartsOn: WeekStart? = null,
    val total: BigInteger? = null,
)

/** Caps for one payee. */
public data class ServiceCaps(
    val cap: BigInteger? = null,
    val dailyCap: BigInteger? = null,
    val window: WindowCap? = null,
    val warningThresholdsBps: List<Int>? = null,
)

/** How a `perResource` key matches a resource. `null` on [ResourceCaps] means exact. */
public enum class ResourceMatch(
    public val wire: String,
) {
    EXACT("exact"),
    PREFIX("prefix"),
    ;

    override fun toString(): String = wire
}

/** Caps for one resource, or every resource under a prefix. */
public data class ResourceCaps(
    val cap: BigInteger? = null,
    val dailyCap: BigInteger? = null,
    val window: WindowCap? = null,
    val match: ResourceMatch? = null,
)

/** Rules for one settlement model. */
public data class ModelRules(
    val enabled: Boolean? = null,
    val minChannelDeposit: BigInteger? = null,
)

/** One sliding rate-limit window. */
public data class RateWindow(
    val windowSeconds: Long,
    val limit: Long,
)

/** What a rate limit counts. */
public enum class RateLimitCount(
    public val wire: String,
) {
    SETTLEMENTS("settlements"),
    ATTEMPTS("attempts"),
    ;

    override fun toString(): String = wire
}

/** Whether a rate limit is shared or kept per payee. */
public enum class RateLimitScope(
    public val wire: String,
) {
    GLOBAL("global"),
    PER_COUNTERPARTY("per-counterparty"),
    ;

    override fun toString(): String = wire
}

/** The rate limit. Exactly one of [requestsPerMinute] and [windows] may be set. */
public data class RateLimit(
    val requestsPerMinute: Long? = null,
    val windows: List<RateWindow>? = null,
    val count: RateLimitCount? = null,
    val scope: RateLimitScope? = null,
    val perCounterpartyKeyLimit: Long? = null,
)

/** A positive fraction. */
public data class Rational(
    val numerator: BigInteger,
    val denominator: BigInteger,
)

/** Whether an adaptive baseline covers an asset, or each asset and payee pair. */
public enum class AdaptiveScope(
    public val wire: String,
) {
    ASSET("asset"),
    ASSET_PAYEE("asset-payee"),
    ;

    override fun toString(): String = wire
}

/** The EWMA detector over committed per-minute spend. */
public data class AdaptiveAnomaly(
    val smoothing: Rational,
    val sensitivity: Rational,
    val warmupPeriods: Long,
    val scope: AdaptiveScope? = null,
    val maxBaselineGrowthPerMinute: BigInteger? = null,
)

/** The anomaly stops. */
public data class Anomaly(
    val maxSpendPerMinute: BigInteger? = null,
    val adaptive: AdaptiveAnomaly? = null,
)

/**
 * A validated policy document, version [VERSION]. Build one with [parse],
 * which migrates older versions and refuses unknown keys with their path.
 * Map iteration order is the document's order, which `perResource` prefix
 * matching relies on.
 */
public data class Policy(
    val mode: PolicyMode? = null,
    val budgets: Budgets? = null,
    val perService: Map<String, ServiceCaps> = emptyMap(),
    val perResource: Map<String, ResourceCaps> = emptyMap(),
    val perModel: Map<SettlementModel, ModelRules> = emptyMap(),
    val rateLimit: RateLimit? = null,
    val anomaly: Anomaly? = null,
    val schema: String? = null,
    /** The version the document was migrated from, or `null` when it was already current. */
    val migratedFrom: Int? = null,
) {
    public companion object {
        /** The policy format this release reads and writes. */
        public const val VERSION: Int = 1

        /** Migrates and strictly validates a parsed document. */
        @JvmStatic
        public fun parse(document: JsonElement): Policy = PolicyParser.parse(document)

        /** Parses JSON text with duplicate keys refused, then validates it. */
        @JvmStatic
        public fun parse(json: String): Policy = parse(StrictJson.parse(json, TollwayErrorCode.INVALID_POLICY))

        /** Every validation problem in [document], empty when it is a valid policy. */
        @JvmStatic
        public fun issues(document: JsonElement): List<PolicyIssue> =
            try {
                parse(document).let { emptyList() }
            } catch (expected: PolicyValidationException) {
                expected.issues
            }
    }
}

/** One validation problem. [path] is empty for the document root. */
public data class PolicyIssue(
    val path: List<String>,
    val message: String,
) {
    /** The path joined with dots, or `(root)`. */
    public fun pathLabel(): String = if (path.isEmpty()) "(root)" else path.joinToString(".")

    override fun toString(): String = "${pathLabel()}: $message"
}

/** Thrown with code `invalid-policy` and every issue when a policy is invalid. */
public class PolicyValidationException(
    issues: List<PolicyIssue>,
) : TollwayException(TollwayErrorCode.INVALID_POLICY, "invalid policy:\n" + issues.joinToString("\n")) {
    public val issues: List<PolicyIssue> = issues.toList()
}
