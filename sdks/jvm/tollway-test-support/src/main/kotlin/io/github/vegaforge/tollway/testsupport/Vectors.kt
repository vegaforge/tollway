package io.github.vegaforge.tollway.testsupport

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.json.StrictJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Loads the shared conformance vectors from `<repo>/spec/vectors`. Vectors
 * are never copied into the SDK, so every language tests the same bytes.
 * Files are parsed strictly: a duplicate key anywhere fails the load.
 */
public object Vectors {
    private val PLAIN_NAME = Regex("[A-Za-z0-9._-]+\\.json")

    /**
     * The repository root: the `tollway.repoRoot` system property the build
     * sets, else the nearest ancestor of the working directory holding both
     * `spec/vectors` and `sdks/jvm`.
     */
    @JvmStatic
    public fun repoRoot(): Path {
        System.getProperty("tollway.repoRoot")?.let { return Paths.get(it).toRealPath() }
        var dir: Path? = Paths.get("").toAbsolutePath()
        while (dir != null) {
            if (Files.isDirectory(dir.resolve("spec/vectors")) && Files.isDirectory(dir.resolve("sdks/jvm"))) return dir
            dir = dir.parent
        }
        error("repository root not found from ${Paths.get("").toAbsolutePath()}")
    }

    /** The path of vector file [name], which must be a plain file name such as `receipts.json`. */
    @JvmStatic
    public fun path(name: String): Path {
        require(PLAIN_NAME.matches(name) && !name.startsWith(".")) { "vector names must be plain file names, got \"$name\"" }
        val path = repoRoot().resolve("spec/vectors").resolve(name)
        require(Files.isRegularFile(path)) { "no vector file $path" }
        return path
    }

    /** The parsed vector file [name]. */
    @JvmStatic
    public fun load(name: String): JsonObject {
        val text = Files.readString(path(name))
        return StrictJson.parse(text, TollwayErrorCode.INVALID_SIGNATURE_ENCODING) as? JsonObject
            ?: error("$name is not a JSON object")
    }

    /** The `vectors` array of file [name], as objects. */
    @JvmStatic
    public fun cases(name: String): List<JsonObject> =
        (load(name)["vectors"] as? JsonArray ?: error("$name has no vectors array")).map { it as JsonObject }
}

/** The string content of a JSON string member. Fails the test when it is not a string. */
public fun JsonElement?.str(): String =
    (
        (this as? JsonPrimitive)?.takeIf {
            it.isString
        } ?: error("expected a JSON string, got $this")
    ).content

/** The member [key] of this object. */
public operator fun JsonElement?.get(key: String): JsonElement? = (this as? JsonObject)?.get(key)

/**
 * Runs [block] and returns the [E] it throws; fails when it returns normally
 * or throws something else. Unlike JUnit's `assertThrows`, the block may
 * return a value, which Kotlin's unused-result check would otherwise flag.
 */
public inline fun <reified E : Throwable> assertThrowsWith(block: () -> Any?): E {
    val thrown = runCatching(block).exceptionOrNull()
    if (thrown !is E) {
        throw AssertionError(
            "expected ${E::class.java.simpleName}, got ${thrown?.let { it::class.java.simpleName } ?: "a normal return"}",
            thrown,
        )
    }
    return thrown
}
