package io.github.vegaforge.tollway.core

import java.math.BigInteger

/**
 * Amounts are integer strings in the asset's smallest unit (Stellar USDC has
 * seven decimals) held as [BigInteger]. No floating point touches an amount.
 */
public object Amounts {
    private val AMOUNT = Regex("[0-9]+")

    /**
     * Parses an amount string. Signs, whitespace, exponents, decimal points and
     * non-ASCII digits are refused with `invalid-amount`. Leading zeros are
     * accepted, as in TypeScript; [format] returns the canonical form.
     */
    @JvmStatic
    public fun parse(text: String): BigInteger {
        if (!AMOUNT.matches(text)) {
            throw TollwayException(TollwayErrorCode.INVALID_AMOUNT, "invalid amount: \"$text\"")
        }
        return BigInteger(text)
    }

    /** Formats a non-negative amount as its integer string. */
    @JvmStatic
    public fun format(value: BigInteger): String {
        if (value.signum() < 0) {
            throw TollwayException(TollwayErrorCode.INVALID_AMOUNT, "invalid amount: $value")
        }
        return value.toString()
    }

    /** True when [text] is a valid amount string. */
    @JvmStatic
    public fun isAmount(text: String): Boolean = AMOUNT.matches(text)
}
