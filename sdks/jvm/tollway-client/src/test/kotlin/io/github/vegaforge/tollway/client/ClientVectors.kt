package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/**
 * The client vectors that scripts/generate-client-vectors.mjs writes from the
 * TypeScript client: challenge parsing, routing and the signed x402 payload.
 */
internal object ClientVectors {
    val document: JsonObject by lazy {
        val text =
            requireNotNull(ClientVectors::class.java.getResourceAsStream("/client-vectors.json")) { "client-vectors.json is missing" }
                .use { String(it.readAllBytes(), Charsets.UTF_8) }
        StrictJson.parse(text, TollwayErrorCode.INVALID_SIGNATURE_ENCODING) as JsonObject
    }

    fun section(name: String): List<JsonObject> = (document[name] as JsonArray).map { it as JsonObject }

    val x402: JsonObject get() = document["x402"] as JsonObject
}
