package io.github.vegaforge.tollway.core.router

import io.github.vegaforge.tollway.core.PaymentOffer
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.policy.MemoryQuarantine

/** Observed traffic toward one counterparty, from a rolling counter. */
public data class TrafficSnapshot(
    val requestsPerMinute: Long,
    val windowSeconds: Long,
)

/** Everything the router weighs when it picks a settlement model for one payment. */
public data class RouteInput
    @JvmOverloads
    constructor(
        val counterparty: String,
        val resource: String,
        val offer: PaymentOffer? = null,
        val traffic: TrafficSnapshot? = null,
        /** Explicit per-route or per-agent configuration. Wins over everything. */
        val override: SettlementModel? = null,
        /** Models the caller's policy permits; `null` means all three. */
        val allowedModels: List<SettlementModel>? = null,
        /** When true, `mpp-channel` is excluded. */
        val quarantined: Boolean = false,
    )

/** Why the router chose a model. */
public enum class RouteReason(
    public val wire: String,
) {
    OVERRIDE("override"),
    OFFER("offer"),
    TRAFFIC("traffic"),
    DEFAULT("default"),
    QUARANTINED("quarantined"),
    ;

    override fun toString(): String = wire
}

/** The model the router chose and why. */
public data class RouteDecision(
    val model: SettlementModel,
    val reason: RouteReason,
)

/** Decides how a payment settles, after packages/core/src/router.ts. */
public fun interface ModelRouter {
    /** The model for [input]. Throws `no-viable-model` or `counterparty-quarantined` when none fits. */
    public fun decide(input: RouteInput): RouteDecision
}

/** Traffic at or above which a counterparty is promoted to (or below which it is demoted from) channels. */
public data class ChannelThreshold(
    val requestsPerMinute: Long,
    val minWindowSeconds: Long,
)

/**
 * The default router: an override wins (unless it asks for `mpp-channel` for
 * a quarantined counterparty), then an opt-in traffic threshold may promote a
 * busy counterparty to channels or demote a quiet one to x402, then the first
 * model in preference order (x402, mpp-charge, mpp-channel) that both the
 * offer and the policy accept, else x402.
 */
public class DefaultModelRouter
    @JvmOverloads
    constructor(
        private val quarantine: MemoryQuarantine? = null,
        private val channelThreshold: ChannelThreshold? = null,
        demotionThreshold: ChannelThreshold? = null,
    ) : ModelRouter {
        private val demotion: ChannelThreshold?

        init {
            channelThreshold?.let(::checkThreshold)
            demotion =
                demotionThreshold?.also(::checkThreshold)
                    ?: channelThreshold?.let {
                        ChannelThreshold(maxOf(1L, it.requestsPerMinute * DEMOTION_PERCENT / PERCENT), it.minWindowSeconds)
                    }
        }

        override fun decide(input: RouteInput): RouteDecision {
            val quarantined = isQuarantined(input)
            input.override?.let { override ->
                if (override == SettlementModel.MPP_CHANNEL && quarantined) {
                    throw TollwayException(
                        TollwayErrorCode.COUNTERPARTY_QUARANTINED,
                        "counterparty \"${input.counterparty}\" is quarantined; cannot override to mpp-channel",
                    )
                }
                return RouteDecision(override, RouteReason.OVERRIDE)
            }
            val allowed = input.allowedModels ?: SettlementModel.entries
            val effective = if (quarantined) allowed.filter { it != SettlementModel.MPP_CHANNEL } else allowed
            byTraffic(input, effective)?.let { return it }
            val offer = input.offer
            if (offer != null) return byOffer(input, offer, effective, quarantined)
            return byDefault(input, effective, quarantined)
        }

        private fun byTraffic(
            input: RouteInput,
            effective: List<SettlementModel>,
        ): RouteDecision? {
            val traffic = input.traffic ?: return null
            val channelOffered = input.offer?.models?.contains(SettlementModel.MPP_CHANNEL) ?: true
            if (SettlementModel.MPP_CHANNEL in effective && channelOffered && atOrAbove(traffic, channelThreshold)) {
                return RouteDecision(SettlementModel.MPP_CHANNEL, RouteReason.TRAFFIC)
            }
            if (SettlementModel.X402 in effective && below(traffic, demotion)) {
                return RouteDecision(SettlementModel.X402, RouteReason.TRAFFIC)
            }
            return null
        }

        /** Traffic at or above [threshold] over at least its window. */
        private fun atOrAbove(
            traffic: TrafficSnapshot,
            threshold: ChannelThreshold?,
        ): Boolean =
            threshold != null &&
                traffic.windowSeconds >= threshold.minWindowSeconds &&
                traffic.requestsPerMinute >= threshold.requestsPerMinute

        /** Traffic below [threshold] over at least its window. */
        private fun below(
            traffic: TrafficSnapshot,
            threshold: ChannelThreshold?,
        ): Boolean =
            threshold != null &&
                traffic.windowSeconds >= threshold.minWindowSeconds &&
                traffic.requestsPerMinute < threshold.requestsPerMinute

        private fun byOffer(
            input: RouteInput,
            offer: PaymentOffer,
            effective: List<SettlementModel>,
            quarantined: Boolean,
        ): RouteDecision {
            val viable =
                PREFERENCE.firstOrNull { it in offer.models && it in effective }
                    ?: throw TollwayException(
                        TollwayErrorCode.NO_VIABLE_MODEL,
                        (if (quarantined) "counterparty \"${input.counterparty}\" is quarantined (mpp-channel excluded); " else "") +
                            "offer for ${offer.resource} accepts [${offer.models.joinToString(", ")}], " +
                            "policy allows [${effective.joinToString(", ")}]",
                    )
            return RouteDecision(viable, if (quarantined) RouteReason.QUARANTINED else RouteReason.OFFER)
        }

        private fun byDefault(
            input: RouteInput,
            effective: List<SettlementModel>,
            quarantined: Boolean,
        ): RouteDecision {
            val reason = if (quarantined) RouteReason.QUARANTINED else RouteReason.DEFAULT
            if (SettlementModel.X402 in effective) return RouteDecision(SettlementModel.X402, reason)
            val fallback =
                PREFERENCE.firstOrNull { it in effective }
                    ?: throw TollwayException(
                        TollwayErrorCode.NO_VIABLE_MODEL,
                        if (quarantined) {
                            "counterparty \"${input.counterparty}\" is quarantined and no non-channel model is allowed"
                        } else {
                            "policy allows no settlement model"
                        },
                    )
            return RouteDecision(fallback, reason)
        }

        /** Fails closed: a quarantine store that cannot answer counts as quarantined. */
        @Suppress("TooGenericExceptionCaught") // Any failure of the store must exclude channels, not fail the route.
        private fun isQuarantined(input: RouteInput): Boolean {
            if (input.quarantined) return true
            val store = quarantine ?: return false
            return try {
                store.lookup(input.counterparty) != null
            } catch (expected: RuntimeException) {
                true
            }
        }

        private companion object {
            val PREFERENCE = listOf(SettlementModel.X402, SettlementModel.MPP_CHARGE, SettlementModel.MPP_CHANNEL)
            const val DEMOTION_PERCENT = 80L
            const val PERCENT = 100L
            const val MAX_SAFE_INTEGER = (1L shl 53) - 1

            fun checkThreshold(threshold: ChannelThreshold) {
                check("requestsPerMinute", threshold.requestsPerMinute)
                check("minWindowSeconds", threshold.minWindowSeconds)
            }

            fun check(
                field: String,
                value: Long,
            ) {
                if (value <= 0 || value > MAX_SAFE_INTEGER) {
                    throw TollwayException(
                        TollwayErrorCode.INVALID_POLICY,
                        "channelThreshold.$field must be a positive finite integer, got $value",
                    )
                }
            }
        }
    }
