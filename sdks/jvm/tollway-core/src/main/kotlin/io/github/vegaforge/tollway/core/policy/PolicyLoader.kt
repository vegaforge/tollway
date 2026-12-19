package io.github.vegaforge.tollway.core.policy

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import java.io.IOException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.nio.file.Path

/** Why a policy file could not be loaded. */
public enum class PolicyLoadErrorKind(
    public val wire: String,
) {
    READ("read"),
    JSON("json"),
    VALIDATION("validation"),
    ;

    override fun toString(): String = wire
}

/** Thrown with code `invalid-policy` when a policy file cannot be read, parsed or validated. */
public class PolicyLoadException(
    public val kind: PolicyLoadErrorKind,
    public val file: Path,
    message: String,
    issues: List<PolicyIssue> = emptyList(),
    cause: Throwable? = null,
) : TollwayException(TollwayErrorCode.INVALID_POLICY, message, cause) {
    public val issues: List<PolicyIssue> = issues.toList()
}

/**
 * Reads a policy file, after packages/core/src/policy-loader.ts. This is the
 * only policy code that touches the file system; [PolicyEngine] does no I/O.
 */
public object PolicyLoader {
    /** Reads, migrates and validates the JSON policy at [file]. */
    @JvmStatic
    public fun load(file: Path): Policy {
        val text =
            try {
                StandardCharsets.UTF_8
                    .newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(java.nio.ByteBuffer.wrap(Files.readAllBytes(file)))
                    .toString()
            } catch (failure: IOException) {
                // Covers bytes that are not UTF-8 too: CharacterCodingException is an IOException.
                throw PolicyLoadException(
                    PolicyLoadErrorKind.READ,
                    file,
                    "cannot read policy file $file: ${failure.message}",
                    cause = failure,
                )
            }
        val document =
            try {
                StrictJson.parse(text, TollwayErrorCode.INVALID_POLICY)
            } catch (failure: TollwayException) {
                throw PolicyLoadException(PolicyLoadErrorKind.JSON, file, "$file is not valid JSON: ${failure.message}", cause = failure)
            }
        return try {
            Policy.parse(document)
        } catch (failure: PolicyValidationException) {
            throw PolicyLoadException(
                PolicyLoadErrorKind.VALIDATION,
                file,
                "invalid policy in $file:\n" + failure.issues.joinToString("\n"),
                failure.issues,
                failure,
            )
        }
    }
}
