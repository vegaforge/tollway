package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.SettlementModel
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.math.BigDecimal
import java.math.BigInteger
import java.time.ZoneId

/**
 * Strict validation of a policy document, after packages/core/src/policy-schema.ts.
 * Every object is strict: an unknown key is an issue at its own path, so a
 * typo such as `budgets.dialy` fails at load time instead of enforcing
 * nothing. Messages follow the TypeScript (zod) wording where the vectors
 * pin them.
 */
internal object PolicyParser {
    private const val LEGACY_VERSION = 0
    private const val MAX_BPS = 10_000L
    private val MAX_SAFE_INTEGER = BigDecimal.valueOf((1L shl 53) - 1)
    private val INTEGER_STRING = Regex("[0-9]+")
    private val POSITIVE_INTEGER_STRING = Regex("[1-9][0-9]*")
    private const val INTEGER_STRING_MESSAGE = "expected an integer string in the asset's smallest unit"

    private val TOP_KEYS =
        setOf("\$schema", "policyVersion", "mode", "budgets", "perService", "perResource", "perModel", "rateLimit", "anomaly")
    private val BUDGET_KEYS = setOf("daily", "weekly", "monthly", "rolling", "warningThresholdsBps", "timezone", "weekStartsOn", "total")
    private val SERVICE_KEYS = setOf("cap", "dailyCap", "window", "warningThresholdsBps")
    private val RESOURCE_KEYS = setOf("cap", "dailyCap", "window", "match")
    private val MODEL_KEYS = setOf("enabled", "minChannelDeposit")
    private val RATE_KEYS = setOf("requestsPerMinute", "windows", "count", "scope", "perCounterpartyKeyLimit")
    private val ADAPTIVE_KEYS = setOf("kind", "smoothing", "sensitivity", "warmupPeriods", "scope", "maxBaselineGrowthPerMinute")

    fun parse(document: JsonElement): Policy {
        val (migrated, from) = migrate(document)
        val reader = Reader()
        val policy = reader.policy(migrated)
        if (reader.issues.isNotEmpty() || policy == null) throw PolicyValidationException(reader.issues)
        return policy.copy(migratedFrom = from)
    }

    /** Version 0 is the unversioned shape; it gains `policyVersion: 1`. */
    private fun migrate(document: JsonElement): Pair<JsonElement, Int?> {
        if (document !is JsonObject) return document to null
        val version = document["policyVersion"]
        val number = (version as? JsonPrimitive)?.takeUnless { it.isString }?.content?.toBigDecimalOrNull()
        return when {
            version == null -> {
                JsonObject(document + ("policyVersion" to JsonPrimitive(Policy.VERSION))) to LEGACY_VERSION
            }

            number != null && number.compareTo(BigDecimal.ZERO) == 0 -> {
                JsonObject(document + ("policyVersion" to JsonPrimitive(Policy.VERSION))) to LEGACY_VERSION
            }

            number != null && number.compareTo(BigDecimal.valueOf(Policy.VERSION.toLong())) == 0 -> {
                document to null
            }

            else -> {
                throw PolicyValidationException(
                    listOf(
                        PolicyIssue(
                            listOf("policyVersion"),
                            "unsupported policy version ${jsDisplay(version)}; supported versions are 0 (legacy) and ${Policy.VERSION}",
                        ),
                    ),
                )
            }
        }
    }

    private fun jsDisplay(value: JsonElement): String =
        when (value) {
            is JsonPrimitive -> value.content
            is JsonArray -> value.joinToString(",") { jsDisplay(it) }
            is JsonObject -> "[object Object]"
        }

    private fun typeName(value: JsonElement?): String =
        when {
            value == null -> "undefined"
            value is JsonNull -> "null"
            value is JsonObject -> "object"
            value is JsonArray -> "array"
            value is JsonPrimitive && value.isString -> "string"
            value is JsonPrimitive && (value.content == "true" || value.content == "false") -> "boolean"
            else -> "number"
        }

    @Suppress("TooManyFunctions")
    private class Reader {
        val issues = mutableListOf<PolicyIssue>()

        fun issue(
            path: List<String>,
            message: String,
        ) {
            issues += PolicyIssue(path, message)
        }

        fun policy(document: JsonElement): Policy? {
            val root = obj(document, emptyList(), TOP_KEYS) ?: return null
            val schema = root["\$schema"]?.let { string(it, listOf("\$schema")) }
            val mode = root["mode"]?.let { enumOf(it, listOf("mode"), PolicyMode.entries) { m -> m.wire } }
            val budgets = root["budgets"]?.let { budgets(it) }
            val perService =
                root["perService"]?.let { record(it, listOf("perService")) { value, path -> service(value, path) } }
            val perResource =
                root["perResource"]?.let { record(it, listOf("perResource")) { value, path -> resource(value, path) } }
            val perModel = root["perModel"]?.let { perModel(it) }
            val rateLimit = root["rateLimit"]?.let { rateLimit(it, listOf("rateLimit")) }
            val anomaly = root["anomaly"]?.let { anomaly(it, listOf("anomaly")) }
            return Policy(
                mode = mode,
                budgets = budgets,
                perService = perService ?: emptyMap(),
                perResource = perResource ?: emptyMap(),
                perModel = perModel ?: emptyMap(),
                rateLimit = rateLimit,
                anomaly = anomaly,
                schema = schema,
            )
        }

        fun obj(
            value: JsonElement?,
            path: List<String>,
            allowed: Set<String>,
        ): JsonObject? {
            if (value !is JsonObject) {
                issue(path, "Invalid input: expected object, received ${typeName(value)}")
                return null
            }
            for (key in value.keys) {
                if (key !in allowed) issue(path + key, "unrecognized key")
            }
            return value
        }

        fun string(
            value: JsonElement?,
            path: List<String>,
        ): String? {
            if (value is JsonPrimitive && value.isString) return value.content
            issue(path, "Invalid input: expected string, received ${typeName(value)}")
            return null
        }

        fun amount(
            value: JsonElement?,
            path: List<String>,
        ): BigInteger? {
            val text = string(value, path) ?: return null
            if (!INTEGER_STRING.matches(text)) {
                issue(path, INTEGER_STRING_MESSAGE)
                return null
            }
            return BigInteger(text)
        }

        fun positiveAmount(
            value: JsonElement?,
            path: List<String>,
        ): BigInteger? {
            val text = string(value, path) ?: return null
            if (!POSITIVE_INTEGER_STRING.matches(text)) {
                issue(path, "expected a positive integer string")
                return null
            }
            return BigInteger(text)
        }

        /** A JSON number that is a safe integer, as `z.number().int()`, at least [min] and at most [max]. */
        fun integer(
            value: JsonElement?,
            path: List<String>,
            min: Long,
            max: Long? = null,
            exclusiveMin: Boolean = false,
        ): Long? {
            val long = safeInteger(value, path) ?: return null
            val problem =
                when {
                    exclusiveMin && long <= min -> "Too small: expected number to be >$min"
                    long < min -> "Too small: expected number to be >=$min"
                    max != null && long > max -> "Too big: expected number to be <=$max"
                    else -> return long
                }
            issue(path, problem)
            return null
        }

        private fun safeInteger(
            value: JsonElement?,
            path: List<String>,
        ): Long? {
            if (typeName(value) != "number") {
                issue(path, "Invalid input: expected number, received ${typeName(value)}")
                return null
            }
            val number = (value as JsonPrimitive).content.toBigDecimalOrNull()
            val integral = number != null && (number.signum() == 0 || number.stripTrailingZeros().scale() <= 0)
            if (number == null || !integral || number.abs() > MAX_SAFE_INTEGER) {
                issue(path, "Invalid input: expected int, received number")
                return null
            }
            return number.toLong()
        }

        fun <E> enumOf(
            value: JsonElement,
            path: List<String>,
            options: List<E>,
            wire: (E) -> String,
        ): E? {
            val text = (value as? JsonPrimitive)?.takeIf { it.isString }?.content
            val match = options.firstOrNull { wire(it) == text }
            if (match == null) {
                issue(path, "Invalid option: expected one of " + options.joinToString("|") { "\"${wire(it)}\"" })
            }
            return match
        }

        fun <T> record(
            value: JsonElement,
            path: List<String>,
            entry: (JsonElement, List<String>) -> T?,
        ): Map<String, T>? {
            if (value !is JsonObject) {
                issue(path, "Invalid input: expected record, received ${typeName(value)}")
                return null
            }
            val out = LinkedHashMap<String, T>()
            for ((key, item) in value) {
                if (key.isEmpty()) {
                    issue(path + key, "Too small: expected string to have >=1 characters")
                    continue
                }
                entry(item, path + key)?.let { out[key] = it }
            }
            return out
        }

        fun windowCap(
            value: JsonElement,
            path: List<String>,
        ): WindowCap? {
            val o = obj(value, path, setOf("windowSeconds", "cap")) ?: return null
            val seconds = integer(o["windowSeconds"], path + "windowSeconds", min = 1)
            val cap = amount(o["cap"], path + "cap")
            return if (seconds != null && cap != null) WindowCap(seconds, cap) else null
        }

        fun thresholds(
            value: JsonElement,
            path: List<String>,
        ): List<Int>? {
            if (value !is JsonArray) {
                issue(path, "Invalid input: expected array, received ${typeName(value)}")
                return null
            }
            if (value.isEmpty()) {
                issue(path, "Too small: expected array to have >=1 items")
                return null
            }
            val out = value.mapIndexed { i, item -> integer(item, path + i.toString(), min = 1, max = MAX_BPS)?.toInt() }
            if (out.any { it == null }) return null
            if (out.toSet().size != out.size) {
                issue(path, "warning thresholds must be unique")
                return null
            }
            return out.filterNotNull()
        }

        fun budgets(value: JsonElement): Budgets? {
            val path = listOf("budgets")
            val o = obj(value, path, BUDGET_KEYS) ?: return null
            return Budgets(
                daily = o["daily"]?.let { amount(it, path + "daily") },
                weekly = o["weekly"]?.let { amount(it, path + "weekly") },
                monthly = o["monthly"]?.let { amount(it, path + "monthly") },
                rolling = o["rolling"]?.let { windowCap(it, path + "rolling") },
                warningThresholdsBps = o["warningThresholdsBps"]?.let { thresholds(it, path + "warningThresholdsBps") },
                timezone = o["timezone"]?.let { timezone(it, path + "timezone") },
                weekStartsOn = o["weekStartsOn"]?.let { enumOf(it, path + "weekStartsOn", WeekStart.entries) { w -> w.wire } },
                total = o["total"]?.let { amount(it, path + "total") },
            )
        }

        fun timezone(
            value: JsonElement,
            path: List<String>,
        ): String? {
            val zone = string(value, path) ?: return null
            val problem =
                when {
                    zone.isEmpty() -> "Too small: expected string to have >=1 characters"
                    !TimeZones.isValid(zone) -> "expected a valid IANA time zone"
                    else -> return zone
                }
            issue(path, problem)
            return null
        }

        fun service(
            value: JsonElement,
            path: List<String>,
        ): ServiceCaps? {
            val o = obj(value, path, SERVICE_KEYS) ?: return null
            return ServiceCaps(
                cap = o["cap"]?.let { amount(it, path + "cap") },
                dailyCap = o["dailyCap"]?.let { amount(it, path + "dailyCap") },
                window = o["window"]?.let { windowCap(it, path + "window") },
                warningThresholdsBps = o["warningThresholdsBps"]?.let { thresholds(it, path + "warningThresholdsBps") },
            )
        }

        fun resource(
            value: JsonElement,
            path: List<String>,
        ): ResourceCaps? {
            val o = obj(value, path, RESOURCE_KEYS) ?: return null
            return ResourceCaps(
                cap = o["cap"]?.let { amount(it, path + "cap") },
                dailyCap = o["dailyCap"]?.let { amount(it, path + "dailyCap") },
                window = o["window"]?.let { windowCap(it, path + "window") },
                match = o["match"]?.let { enumOf(it, path + "match", ResourceMatch.entries) { m -> m.wire } },
            )
        }

        fun perModel(value: JsonElement): Map<SettlementModel, ModelRules>? {
            val path = listOf("perModel")
            if (value !is JsonObject) {
                issue(path, "Invalid input: expected record, received ${typeName(value)}")
                return null
            }
            val out = LinkedHashMap<SettlementModel, ModelRules>()
            for ((key, item) in value) {
                val model = SettlementModel.fromWire(key)
                if (model == null) {
                    issue(path + key, "Invalid key in record")
                } else {
                    modelRules(item, path + key)?.let { out[model] = it }
                }
            }
            return out
        }

        fun modelRules(
            value: JsonElement,
            path: List<String>,
        ): ModelRules? {
            val o = obj(value, path, MODEL_KEYS) ?: return null
            val enabled =
                o["enabled"]?.let { raw ->
                    if (typeName(raw) == "boolean") {
                        (raw as JsonPrimitive).content == "true"
                    } else {
                        null.also { issue(path + "enabled", "Invalid input: expected boolean, received ${typeName(raw)}") }
                    }
                }
            return ModelRules(enabled, o["minChannelDeposit"]?.let { amount(it, path + "minChannelDeposit") })
        }

        fun rateLimit(
            value: JsonElement,
            path: List<String>,
        ): RateLimit? {
            val o = obj(value, path, RATE_KEYS) ?: return null
            val perMinute = o["requestsPerMinute"]?.let { integer(it, path + "requestsPerMinute", min = 0) }
            val windows =
                o["windows"]?.let { raw ->
                    if (raw !is JsonArray) {
                        null.also { issue(path + "windows", "Invalid input: expected array, received ${typeName(raw)}") }
                    } else if (raw.isEmpty()) {
                        null.also { issue(path + "windows", "Too small: expected array to have >=1 items") }
                    } else {
                        raw.mapIndexed { i, item -> rateWindow(item, path + "windows" + i.toString()) }
                    }
                }
            if (o.containsKey("requestsPerMinute") && o.containsKey("windows")) {
                issue(path + "windows", "set either requestsPerMinute or windows, not both")
            }
            return RateLimit(
                requestsPerMinute = perMinute,
                windows = windows?.takeIf { list -> list.all { it != null } }?.filterNotNull(),
                count = o["count"]?.let { enumOf(it, path + "count", RateLimitCount.entries) { c -> c.wire } },
                scope = o["scope"]?.let { enumOf(it, path + "scope", RateLimitScope.entries) { s -> s.wire } },
                perCounterpartyKeyLimit = o["perCounterpartyKeyLimit"]?.let { integer(it, path + "perCounterpartyKeyLimit", min = 1) },
            )
        }

        fun rateWindow(
            value: JsonElement,
            path: List<String>,
        ): RateWindow? {
            val o = obj(value, path, setOf("windowSeconds", "limit")) ?: return null
            val seconds = integer(o["windowSeconds"], path + "windowSeconds", min = 1)
            val limit = integer(o["limit"], path + "limit", min = 0)
            return if (seconds != null && limit != null) RateWindow(seconds, limit) else null
        }

        fun rational(
            value: JsonElement?,
            path: List<String>,
        ): Rational? {
            val o = obj(value, path, setOf("numerator", "denominator")) ?: return null
            val numerator = positiveAmount(o["numerator"], path + "numerator")
            val denominator = positiveAmount(o["denominator"], path + "denominator")
            return if (numerator != null && denominator != null) Rational(numerator, denominator) else null
        }

        fun anomaly(
            value: JsonElement,
            path: List<String>,
        ): Anomaly? {
            val o = obj(value, path, setOf("maxSpendPerMinute", "adaptive")) ?: return null
            return Anomaly(
                maxSpendPerMinute = o["maxSpendPerMinute"]?.let { amount(it, path + "maxSpendPerMinute") },
                adaptive = o["adaptive"]?.let { adaptive(it, path + "adaptive") },
            )
        }

        fun adaptive(
            value: JsonElement,
            path: List<String>,
        ): AdaptiveAnomaly? {
            val o = obj(value, path, ADAPTIVE_KEYS) ?: return null
            val kind = o["kind"]
            if (!(kind is JsonPrimitive && kind.isString && kind.content == "ewma")) {
                issue(path + "kind", "Invalid input: expected \"ewma\"")
            }
            val smoothing = rational(o["smoothing"], path + "smoothing")
            if (smoothing != null && smoothing.numerator > smoothing.denominator) {
                issue(path + "smoothing", "smoothing must be no greater than one")
            }
            val sensitivity = rational(o["sensitivity"], path + "sensitivity")
            val warmup = integer(o["warmupPeriods"], path + "warmupPeriods", min = 0, exclusiveMin = true)
            val scope = o["scope"]?.let { enumOf(it, path + "scope", AdaptiveScope.entries) { s -> s.wire } }
            val growth = o["maxBaselineGrowthPerMinute"]?.let { amount(it, path + "maxBaselineGrowthPerMinute") }
            if (smoothing == null || sensitivity == null || warmup == null) return null
            return AdaptiveAnomaly(smoothing, sensitivity, warmup, scope, growth)
        }
    }
}

/** IANA zone names, as `Intl.DateTimeFormat` accepts them. */
internal object TimeZones {
    private val byLowerName: Map<String, String> =
        (ZoneId.getAvailableZoneIds() + "UTC").associateBy { it.lowercase() }

    fun isValid(name: String): Boolean = name.isNotBlank() && byLowerName.containsKey(name.lowercase())

    /** The zone for a name [isValid] accepted. */
    fun zone(name: String): ZoneId = ZoneId.of(byLowerName.getValue(name.lowercase()))
}
