package io.github.vegaforge.tollway.core.json

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * RFC 8785 JSON Canonicalization Scheme (JCS), as
 * `packages/core/src/receipt/canonical.ts` implements it.
 *
 * Object keys sort by UTF-16 code unit (Kotlin's [String.compareTo] order),
 * numbers use ECMAScript `Number::toString`, and strings use `JSON.stringify`
 * escaping. Values outside the I-JSON subset, such as a lone surrogate or a
 * non-finite number, are refused with `canonicalization-failed` and the JSON
 * path of the value.
 */
public object CanonicalJson {
    /** The canonical text of [value]. */
    @JvmStatic
    public fun canonicalize(value: JsonElement): String {
        val out = StringBuilder()
        walk(value, "$", out, sortKeys = true)
        return out.toString()
    }

    /**
     * `JSON.stringify` of [value]: compact, members in their existing order,
     * numbers and strings formatted as in [canonicalize]. Header codecs use
     * this, so a header keeps the sender's key order.
     */
    @JvmStatic
    public fun stringify(value: JsonElement): String {
        val out = StringBuilder()
        walk(value, "$", out, sortKeys = false)
        return out.toString()
    }

    /** The UTF-8 bytes of [canonicalize]: exactly what a receipt signature covers. */
    @JvmStatic
    public fun canonicalBytes(value: JsonElement): ByteArray = canonicalize(value).toByteArray(Charsets.UTF_8)

    private fun fail(
        subject: String,
        path: String,
    ): Nothing = throw TollwayException(TollwayErrorCode.CANONICALIZATION_FAILED, "$subject at $path")

    private fun walk(
        value: JsonElement,
        path: String,
        out: StringBuilder,
        sortKeys: Boolean,
    ) {
        when (value) {
            is JsonNull -> {
                out.append("null")
            }

            is JsonPrimitive -> {
                primitive(value, path, out)
            }

            is JsonArray -> {
                out.append('[')
                value.forEachIndexed { index, item ->
                    if (index > 0) out.append(',')
                    walk(item, "$path[$index]", out, sortKeys)
                }
                out.append(']')
            }

            is JsonObject -> {
                out.append('{')
                var first = true
                for (key in if (sortKeys) value.keys.sorted() else value.keys) {
                    val member = "$path.$key"
                    loneSurrogate(key)?.let { fail("lone $it surrogate in object key", member) }
                    if (!first) out.append(',')
                    first = false
                    quote(key, out)
                    out.append(':')
                    walk(value.getValue(key), member, out, sortKeys)
                }
                out.append('}')
            }
        }
    }

    private fun primitive(
        value: JsonPrimitive,
        path: String,
        out: StringBuilder,
    ) {
        if (value.isString) {
            loneSurrogate(value.content)?.let { fail("lone $it surrogate in string", path) }
            quote(value.content, out)
            return
        }
        when (value.content) {
            "true", "false" -> {
                out.append(value.content)
            }

            else -> {
                val number =
                    value.content.toDoubleOrNull() ?: fail("invalid number ${value.content}", path)
                if (!number.isFinite()) fail("non-finite number ${value.content}", path)
                out.append(EcmaNumber.format(number))
            }
        }
    }

    /** "high" or "low" for the first lone surrogate in [text], or `null`. */
    private fun loneSurrogate(text: String): String? {
        var i = 0
        while (i < text.length) {
            val c = text[i]
            if (Character.isHighSurrogate(c)) {
                if (i + 1 < text.length && Character.isLowSurrogate(text[i + 1])) {
                    i += 2
                    continue
                }
                return "high"
            }
            if (Character.isLowSurrogate(c)) return "low"
            i++
        }
        return null
    }

    /** `JSON.stringify` string escaping: only `"`, `\` and C0 controls are escaped. */
    internal fun quote(
        text: String,
        out: StringBuilder,
    ) {
        out.append('"')
        for (c in text) {
            when (c) {
                '"' -> {
                    out.append("\\\"")
                }

                '\\' -> {
                    out.append("\\\\")
                }

                '\b' -> {
                    out.append("\\b")
                }

                '\u000c' -> {
                    out.append("\\f")
                }

                '\n' -> {
                    out.append("\\n")
                }

                '\r' -> {
                    out.append("\\r")
                }

                '\t' -> {
                    out.append("\\t")
                }

                else -> {
                    if (c < ' ') {
                        out.append("\\u").append(String.format(java.util.Locale.ROOT, "%04x", c.code))
                    } else {
                        out.append(c)
                    }
                }
            }
        }
        out.append('"')
    }
}
