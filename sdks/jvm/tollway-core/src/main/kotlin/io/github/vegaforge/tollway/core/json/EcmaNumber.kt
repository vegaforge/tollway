package io.github.vegaforge.tollway.core.json

import java.math.BigDecimal
import java.math.MathContext
import java.math.RoundingMode

/**
 * ECMAScript `Number::toString` for finite doubles, the number format RFC 8785
 * section 3.2.2.3 requires.
 *
 * The digits are the shortest decimal that reads back as the same double and,
 * among those, the closest to it (ECMA-262 6.1.6.1.20). They are computed with
 * [BigDecimal] rather than taken from [Double.toString], because the JDK only
 * guarantees shortest output from release 19 and this SDK runs on 17.
 */
internal object EcmaNumber {
    private const val MAX_SIGNIFICANT_DIGITS = 17
    private const val MAX_PLAIN_EXPONENT = 21
    private const val MIN_PLAIN_EXPONENT = -6

    fun format(value: Double): String {
        require(value.isFinite()) { "non-finite number $value" }
        if (value == 0.0) return "0" // covers -0.0, which ECMAScript prints as "0"
        val sign = if (value < 0) "-" else ""
        val (digits, n) = shortest(Math.abs(value))
        return sign + layout(digits, n)
    }

    /**
     * The shortest digit string `s` and exponent `n` such that
     * `0.s * 10^n` reads back as [value].
     */
    private fun shortest(value: Double): Pair<String, Int> {
        val exact = BigDecimal(value)
        for (precision in 1..MAX_SIGNIFICANT_DIGITS) {
            val context = MathContext(precision, RoundingMode.HALF_EVEN)
            val candidates =
                listOf(
                    exact.round(context),
                    exact.round(MathContext(precision, RoundingMode.FLOOR)),
                    exact.round(MathContext(precision, RoundingMode.CEILING)),
                ).filter { it.toDouble() == value }
            val best = candidates.minByOrNull { it.subtract(exact).abs() } ?: continue
            return digitsAndExponent(best)
        }
        error("no round-tripping decimal for $value")
    }

    private fun digitsAndExponent(decimal: BigDecimal): Pair<String, Int> {
        val stripped = decimal.stripTrailingZeros()
        val digits = stripped.unscaledValue().toString()
        // value = digits * 10^-scale = 0.digits * 10^(len - scale)
        return digits to digits.length - stripped.scale()
    }

    private fun layout(
        digits: String,
        n: Int,
    ): String {
        val k = digits.length
        return when {
            n in k..MAX_PLAIN_EXPONENT -> {
                digits + "0".repeat(n - k)
            }

            n in 1..MAX_PLAIN_EXPONENT -> {
                digits.substring(0, n) + "." + digits.substring(n)
            }

            n in (MIN_PLAIN_EXPONENT + 1)..0 -> {
                "0." + "0".repeat(-n) + digits
            }

            else -> {
                val exponent = n - 1
                val mantissa = if (k == 1) digits else digits[0] + "." + digits.substring(1)
                mantissa + "e" + (if (exponent >= 0) "+" else "-") + Math.abs(exponent)
            }
        }
    }
}
