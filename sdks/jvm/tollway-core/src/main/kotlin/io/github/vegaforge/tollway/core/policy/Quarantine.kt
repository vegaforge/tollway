package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.receipt.Timestamps
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.time.Clock
import java.time.Duration
import java.time.Instant

/** The proven drift that put a counterparty in quarantine. */
public data class QuarantineDrift
    @JvmOverloads
    constructor(
        val kind: String,
        val detail: String,
        val channelId: String? = null,
    ) {
        /** The drift as the TypeScript record carries it. */
        public fun toJson(): JsonObject =
            buildJsonObject {
                put("kind", kind)
                put("detail", detail)
                channelId?.let { put("channelId", it) }
            }
    }

/** One quarantine record, with the release audit fields once it is lifted. */
public data class QuarantineEntry(
    val counterparty: String,
    val reason: String,
    val drift: QuarantineDrift,
    val quarantinedAt: Instant,
    val releasedBy: String? = null,
    val releasedAt: Instant? = null,
) {
    /** The entry as the TypeScript record carries it. */
    public fun toJson(): JsonObject =
        buildJsonObject {
            put("counterparty", counterparty)
            put("reason", reason)
            put("drift", drift.toJson())
            put("quarantinedAt", Timestamps.format(quarantinedAt))
            releasedBy?.let { put("releasedBy", it) }
            releasedAt?.let { put("releasedAt", Timestamps.format(it)) }
        }
}

/**
 * Counterparties quarantined for proven reconciliation drift, in memory,
 * after packages/core/src/quarantine.ts. A quarantine stays until an audited
 * release names who lifted it, or until [autoReleaseAfter] passes. Thread-safe.
 */
public class MemoryQuarantine
    @JvmOverloads
    constructor(
        private val clock: Clock = Clock.systemUTC(),
        private val autoReleaseAfter: Duration? = null,
    ) {
        private val active = HashMap<String, Int>()
        private val log = ArrayList<QuarantineEntry>()

        init {
            if (autoReleaseAfter != null && (autoReleaseAfter.isNegative || autoReleaseAfter.isZero)) {
                throw TollwayException(TollwayErrorCode.INVALID_POLICY, "autoReleaseAfter must be positive")
            }
        }

        private fun now(): Instant = Instant.ofEpochMilli(clock.millis())

        /** Lifts [counterparty]'s quarantine when [autoReleaseAfter] has passed. */
        private fun expire(counterparty: String) {
            val index = active[counterparty] ?: return
            val after = autoReleaseAfter ?: return
            val entry = log[index]
            val current = now()
            if (Duration.between(entry.quarantinedAt, current) >= after) {
                log[index] = entry.copy(releasedBy = AUTO_EXPIRY, releasedAt = current)
                active.remove(counterparty)
            }
        }

        /** The log index of [counterparty]'s live entry, after auto-release. */
        private fun live(counterparty: String): Int? {
            expire(counterparty)
            return active[counterparty]
        }

        /** Quarantines [counterparty], or returns its live entry unchanged. */
        @Synchronized
        public fun quarantine(
            counterparty: String,
            reason: String,
            drift: QuarantineDrift,
        ): QuarantineEntry {
            if (counterparty.isBlank()) {
                throw TollwayException(TollwayErrorCode.INVALID_POLICY, "quarantine counterparty must not be empty")
            }
            live(counterparty)?.let { return log[it] }
            val entry = QuarantineEntry(counterparty, reason, drift, now())
            log += entry
            active[counterparty] = log.lastIndex
            return entry
        }

        /** Lifts [counterparty]'s quarantine, recording [releasedBy]. `null` when none was live. */
        @Synchronized
        public fun release(
            counterparty: String,
            releasedBy: String,
        ): QuarantineEntry? {
            if (releasedBy.isBlank()) {
                throw TollwayException(TollwayErrorCode.INVALID_POLICY, "release requires a non-empty releasedBy")
            }
            val index = live(counterparty) ?: return null
            val released = log[index].copy(releasedBy = releasedBy, releasedAt = now())
            log[index] = released
            active.remove(counterparty)
            return released
        }

        /** [counterparty]'s live entry, or `null`. */
        @Synchronized
        public fun lookup(counterparty: String): QuarantineEntry? = live(counterparty)?.let { log[it] }

        /** Every entry for [counterparty], oldest first. */
        @Synchronized
        public fun history(counterparty: String): List<QuarantineEntry> {
            expire(counterparty)
            return log.filter { it.counterparty == counterparty }
        }

        /** Every entry, oldest first. */
        @Synchronized
        public fun history(): List<QuarantineEntry> {
            active.keys.toList().forEach(::expire)
            return log.toList()
        }

        private companion object {
            const val AUTO_EXPIRY = "auto-expiry"
        }
    }
