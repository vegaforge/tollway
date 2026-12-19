package io.github.vegaforge.tollway.core

/** The three ways a payment can settle. [wire] is the JSON spelling. */
public enum class SettlementModel(
    public val wire: String,
) {
    X402("x402"),
    MPP_CHARGE("mpp-charge"),
    MPP_CHANNEL("mpp-channel"),
    ;

    override fun toString(): String = wire

    public companion object {
        /** The model spelled [wire], or `null`. */
        @JvmStatic
        public fun fromWire(wire: String): SettlementModel? = entries.firstOrNull { it.wire == wire }
    }
}

/**
 * A Stellar network by Tollway's own name. [caip2] is the x402 network id.
 */
public enum class StellarNetwork(
    public val wire: String,
    public val caip2: String,
) {
    TESTNET("testnet", "stellar:testnet"),
    MAINNET("mainnet", "stellar:pubnet"),
    ;

    override fun toString(): String = wire

    public companion object {
        /** The network named [wire] (`testnet` or `mainnet`), or `null`. */
        @JvmStatic
        public fun fromWire(wire: String): StellarNetwork? = entries.firstOrNull { it.wire == wire }

        /** The network with x402 id [caip2] (`stellar:testnet`, `stellar:pubnet`), or `null`. */
        @JvmStatic
        public fun fromCaip2(caip2: String): StellarNetwork? = entries.firstOrNull { it.caip2 == caip2 }
    }
}
