package io.github.vegaforge.tollway.core.receipt

import io.github.vegaforge.tollway.core.Amounts
import io.github.vegaforge.tollway.core.SettlementModel
import io.github.vegaforge.tollway.core.StellarNetwork
import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * The strict receipt schema (`packages/core/src/receipt/schema.ts`, strict
 * per ADR-2026-11-18-strict-receipt-verification): every field typed, no
 * unknown key at any level, and the v2 rules.
 */
internal object ReceiptSchema {
    private val COMMON = listOf("id", "payer", "payee", "amount", "asset", "resource", "model", "settlement", "network", "issuedAt")
    private val V1_KEYS = setOf("version") + COMMON
    private val V2_KEYS = V1_KEYS + setOf("offerHash", "method", "expiresAt")
    private val SIGNATURE_KEYS = setOf("keyId", "algorithm", "value")

    private class Problems {
        val items = mutableListOf<String>()

        fun add(
            path: String,
            message: String,
        ) {
            items += "$path: $message"
        }
    }

    fun parseSigned(json: JsonElement): SignedReceipt {
        val problems = Problems()
        val result = readSigned(json, problems)
        if (result == null || problems.items.isNotEmpty()) {
            throw TollwayException(TollwayErrorCode.CORRUPT_RECEIPT, problems.items.joinToString("; ").ifEmpty { "invalid receipt" })
        }
        return result
    }

    fun validateBody(body: ReceiptBody): ReceiptBody {
        val problems = Problems()
        readBody(body.toJson(), problems)
        if (problems.items.isNotEmpty()) {
            throw TollwayException(TollwayErrorCode.INVALID_RECEIPT, problems.items.joinToString("; "))
        }
        return body
    }

    private fun readSigned(
        json: JsonElement,
        problems: Problems,
    ): SignedReceipt? {
        if (json !is JsonObject) {
            problems.add("(root)", "Expected object")
            return null
        }
        unknownKeys(json, setOf("receipt", "signature"), "(root)", problems)
        val body = json["receipt"]
        val receipt = if (body == null) null.also { problems.add("receipt", "Required") } else readBody(body, problems)
        val signature = readSignature(json["signature"], problems)
        return if (receipt != null && signature != null) SignedReceipt(receipt, signature) else null
    }

    private fun readSignature(
        json: JsonElement?,
        problems: Problems,
    ): ReceiptSignature? {
        if (json !is JsonObject) {
            problems.add("signature", if (json == null) "Required" else "Expected object")
            return null
        }
        unknownKeys(json, SIGNATURE_KEYS, "signature", problems)
        val keyId = nonEmpty(json, "keyId", "signature", problems)
        val algorithm = nonEmpty(json, "algorithm", "signature", problems)
        val value = nonEmpty(json, "value", "signature", problems)
        return if (keyId != null && algorithm != null && value != null) ReceiptSignature(keyId, algorithm, value) else null
    }

    @Suppress("CyclomaticComplexMethod", "LongMethod")
    private fun readBody(
        json: JsonElement,
        problems: Problems,
    ): ReceiptBody? {
        if (json !is JsonObject) {
            problems.add("receipt", "Expected object")
            return null
        }
        val version = (json["version"] as? JsonPrimitive)?.takeIf { !it.isString }?.content
        if (version != "1" && version != "2") {
            problems.add("receipt.version", "Invalid discriminator value. Expected '1' | '2'")
            return null
        }
        val v2 = version == "2"
        unknownKeys(json, if (v2) V2_KEYS else V1_KEYS, "receipt", problems)
        val start = problems.items.size
        val id = nonEmpty(json, "id", "receipt", problems)
        val payer = nonEmpty(json, "payer", "receipt", problems)
        val payee = nonEmpty(json, "payee", "receipt", problems)
        val amount = string(json, "amount", "receipt", problems)
        if (amount != null && !Amounts.isAmount(amount)) problems.add("receipt.amount", "must be an integer string")
        val asset = nonEmpty(json, "asset", "receipt", problems)
        val resource = nonEmpty(json, "resource", "receipt", problems)
        val model =
            string(json, "model", "receipt", problems)?.let {
                SettlementModel.fromWire(it) ?: null.also { _ -> problems.add("receipt.model", "Invalid enum value") }
            }
        val network =
            string(json, "network", "receipt", problems)?.let {
                StellarNetwork.fromWire(it) ?: null.also { _ -> problems.add("receipt.network", "Invalid enum value") }
            }
        val issuedAt = timestamp(json, "issuedAt", problems, required = true)
        val settlement = readSettlement(json["settlement"], model, problems)
        var offerHash: String? = null
        var method: String? = null
        var expiresAt: String? = null
        if (v2) {
            offerHash = nonEmpty(json, "offerHash", "receipt", problems)
            method = nonEmpty(json, "method", "receipt", problems)
            expiresAt = timestamp(json, "expiresAt", problems, required = false)
            if (issuedAt != null && expiresAt != null && Timestamps.parse(expiresAt)!! <= Timestamps.parse(issuedAt)!!) {
                problems.add("receipt.expiresAt", "expiresAt must be strictly after issuedAt")
            }
        }
        if (problems.items.size != start) return null
        return ReceiptBody(
            if (v2) 2 else 1,
            id!!,
            payer!!,
            payee!!,
            amount!!,
            asset!!,
            resource!!,
            model!!,
            settlement!!,
            network!!,
            issuedAt!!,
            offerHash,
            method,
            expiresAt,
        )
    }

    @Suppress("CyclomaticComplexMethod") // One branch per schema rule, as in schema.ts.
    private fun readSettlement(
        json: JsonElement?,
        model: SettlementModel?,
        problems: Problems,
    ): SettlementReference? {
        if (json !is JsonObject) {
            problems.add("receipt.settlement", if (json == null) "Required" else "Expected object")
            return null
        }
        val reference =
            when (val kind = (json["kind"] as? JsonPrimitive)?.takeIf { it.isString }?.content) {
                "transaction" -> {
                    unknownKeys(json, setOf("kind", "txHash"), "receipt.settlement", problems)
                    nonEmpty(json, "txHash", "receipt.settlement", problems)?.let { SettlementReference.Transaction(it) }
                }

                "channel-commitment" -> {
                    unknownKeys(json, setOf("kind", "channelId", "sequence"), "receipt.settlement", problems)
                    val channelId = nonEmpty(json, "channelId", "receipt.settlement", problems)
                    val sequence =
                        (json["sequence"] as? JsonPrimitive)
                            ?.takeIf { !it.isString }
                            ?.content
                            ?.toLongOrNull()
                            ?.takeIf { it >= 0 }
                    if (sequence == null) problems.add("receipt.settlement.sequence", "must be a non-negative integer")
                    if (channelId != null && sequence != null) SettlementReference.ChannelCommitment(channelId, sequence) else null
                }

                else -> {
                    null.also { problems.add("receipt.settlement.kind", "Invalid discriminator value: ${kind ?: "missing"}") }
                }
            }
        if (reference != null && model != null) {
            val expected = if (model == SettlementModel.MPP_CHANNEL) "channel-commitment" else "transaction"
            if (reference.kind != expected) {
                problems.add("receipt.settlement", "model \"${model.wire}\" settles via \"$expected\", got \"${reference.kind}\"")
                return null
            }
        }
        return reference
    }

    private fun timestamp(
        json: JsonObject,
        key: String,
        problems: Problems,
        required: Boolean,
    ): String? {
        if (!required && key !in json) return null
        val text = string(json, key, "receipt", problems) ?: return null
        if (Timestamps.parse(text) == null) {
            problems.add("receipt.$key", "must be a UTC ISO 8601 timestamp")
            return null
        }
        return text
    }

    private fun unknownKeys(
        json: JsonObject,
        allowed: Set<String>,
        path: String,
        problems: Problems,
    ) {
        for (key in json.keys - allowed) problems.add(path, "Unrecognized key: \"$key\"")
    }

    private fun string(
        json: JsonObject,
        key: String,
        path: String,
        problems: Problems,
    ): String? {
        val value = json[key]
        if (value == null) {
            problems.add("$path.$key", "Required")
            return null
        }
        val text = (value as? JsonPrimitive)?.takeIf { it.isString }?.content
        if (text == null) problems.add("$path.$key", "Expected string")
        return text
    }

    private fun nonEmpty(
        json: JsonObject,
        key: String,
        path: String,
        problems: Problems,
    ): String? {
        val text = string(json, key, path, problems) ?: return null
        if (text.isEmpty()) {
            problems.add("$path.$key", "must be a non-empty string")
            return null
        }
        return text
    }
}
