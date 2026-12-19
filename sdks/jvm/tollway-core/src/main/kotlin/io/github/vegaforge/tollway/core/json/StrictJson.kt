package io.github.vegaforge.tollway.core.json

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * A strict RFC 8259 JSON reader for untrusted input.
 *
 * Unlike a lenient parser it refuses duplicate object keys at any depth (a
 * duplicate lets two readers see different values), trailing content, and
 * anything outside the JSON grammar. Numbers keep their literal text, so an
 * amount or a vector value is never rounded through a `double` on the way in.
 * Objects keep member order, which header encoding preserves.
 */
public object StrictJson {
    private const val MAX_DEPTH = 512
    private const val UNICODE_ESCAPE_DIGITS = 4
    private const val HEX_RADIX = 16
    private val SIMPLE_ESCAPES =
        mapOf('"' to '"', '\\' to '\\', '/' to '/', 'b' to '\b', 'f' to '\u000c', 'n' to '\n', 'r' to '\r', 't' to '\t')

    /**
     * Parses [text]. Throws [TollwayException] with [errorCode] when the text
     * is not exactly one JSON value.
     */
    @JvmStatic
    @JvmOverloads
    public fun parse(
        text: String,
        errorCode: TollwayErrorCode = TollwayErrorCode.INVALID_SIGNATURE_ENCODING,
    ): JsonElement = Reader(text, errorCode).document()

    private class Reader(
        private val text: String,
        private val errorCode: TollwayErrorCode,
    ) {
        private var pos = 0

        fun document(): JsonElement {
            skipWhitespace()
            val value = value(0)
            skipWhitespace()
            if (pos != text.length) fail("unexpected content after the JSON value")
            return value
        }

        private fun fail(detail: String): Nothing = throw TollwayException(errorCode, "invalid JSON at offset $pos: $detail")

        private fun skipWhitespace() {
            while (pos < text.length && text[pos] in " \t\n\r") pos++
        }

        private fun value(depth: Int): JsonElement {
            if (depth > MAX_DEPTH) fail("nesting is deeper than $MAX_DEPTH")
            if (pos >= text.length) fail("unexpected end of input")
            return when (val c = text[pos]) {
                '{' -> objectValue(depth)
                '[' -> arrayValue(depth)
                '"' -> JsonPrimitive(string())
                't' -> literal("true", JsonPrimitive(true))
                'f' -> literal("false", JsonPrimitive(false))
                'n' -> literal("null", JsonNull)
                else -> if (c == '-' || c in '0'..'9') number() else fail("unexpected character '$c'")
            }
        }

        private fun literal(
            word: String,
            result: JsonElement,
        ): JsonElement {
            if (!text.startsWith(word, pos)) fail("expected $word")
            pos += word.length
            return result
        }

        private fun objectValue(depth: Int): JsonObject {
            pos++
            val members = LinkedHashMap<String, JsonElement>()
            skipWhitespace()
            if (peek() == '}') {
                pos++
                return JsonObject(members)
            }
            while (true) {
                skipWhitespace()
                if (peek() != '"') fail("expected an object key")
                val keyOffset = pos
                val key = string()
                if (members.containsKey(key)) {
                    pos = keyOffset
                    fail("duplicate object key \"$key\"")
                }
                skipWhitespace()
                expect(':')
                skipWhitespace()
                members[key] = value(depth + 1)
                skipWhitespace()
                when (next()) {
                    ',' -> continue
                    '}' -> return JsonObject(members)
                    else -> fail("expected ',' or '}'")
                }
            }
        }

        private fun arrayValue(depth: Int): JsonArray {
            pos++
            val items = ArrayList<JsonElement>()
            skipWhitespace()
            if (peek() == ']') {
                pos++
                return JsonArray(items)
            }
            while (true) {
                skipWhitespace()
                items += value(depth + 1)
                skipWhitespace()
                when (next()) {
                    ',' -> continue
                    ']' -> return JsonArray(items)
                    else -> fail("expected ',' or ']'")
                }
            }
        }

        private fun string(): String {
            expect('"')
            val out = StringBuilder()
            while (true) {
                if (pos >= text.length) fail("unterminated string")
                val c = text[pos++]
                when {
                    c == '"' -> return out.toString()
                    c == '\\' -> escape(out)
                    c < ' ' -> fail("unescaped control character in string")
                    else -> out.append(c)
                }
            }
        }

        private fun escape(out: StringBuilder) {
            if (pos >= text.length) fail("unterminated escape")
            val e = text[pos++]
            SIMPLE_ESCAPES[e]?.let {
                out.append(it)
                return
            }
            if (e != 'u') fail("invalid escape '\\$e'")
            if (pos + UNICODE_ESCAPE_DIGITS > text.length) fail("truncated \\u escape")
            val hex = text.substring(pos, pos + UNICODE_ESCAPE_DIGITS)
            if (!hex.all { Character.digit(it, HEX_RADIX) >= 0 }) fail("invalid \\u escape")
            out.append(hex.toInt(HEX_RADIX).toChar())
            pos += UNICODE_ESCAPE_DIGITS
        }

        private fun number(): JsonElement {
            val start = pos
            if (peek() == '-') pos++
            when {
                peek() == '0' -> pos++
                peek() in '1'..'9' -> digits()
                else -> fail("invalid number")
            }
            if (peek() == '.') {
                pos++
                if (peek() !in '0'..'9') fail("invalid number fraction")
                digits()
            }
            if (peek() == 'e' || peek() == 'E') {
                pos++
                if (peek() == '+' || peek() == '-') pos++
                if (peek() !in '0'..'9') fail("invalid number exponent")
                digits()
            }
            // Re-parse the validated literal so the element keeps its exact text.
            return Json.parseToJsonElement(text.substring(start, pos))
        }

        private fun digits() {
            while (peek() in '0'..'9') pos++
        }

        private fun peek(): Char = if (pos < text.length) text[pos] else '\u0000'

        private fun next(): Char {
            if (pos >= text.length) fail("unexpected end of input")
            return text[pos++]
        }

        private fun expect(c: Char) {
            if (next() != c) {
                pos--
                fail("expected '$c'")
            }
        }
    }
}
