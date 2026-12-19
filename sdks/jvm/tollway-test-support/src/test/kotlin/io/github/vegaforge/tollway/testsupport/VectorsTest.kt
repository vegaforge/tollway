package io.github.vegaforge.tollway.testsupport

import io.github.vegaforge.tollway.core.TollwayException
import io.github.vegaforge.tollway.core.json.StrictJson
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import java.nio.file.Files

class VectorsTest {
    @Test
    fun `finds the repository root`() {
        val root = Vectors.repoRoot()
        assertTrue(Files.isRegularFile(root.resolve("spec/VERSION")))
        assertTrue(Files.isDirectory(root.resolve("sdks/jvm")))
    }

    @Test
    fun `loads every shared vector file`() {
        for (name in listOf("headers.json", "offers.json", "receipts.json", "canonical-and-ed25519.json", "numbers.json", "policy.json")) {
            assertTrue(Vectors.load(name).isNotEmpty(), name)
        }
        assertEquals(7, Vectors.cases("receipts.json").size)
    }

    @Test
    fun `refuses names that are not plain file names`() {
        for (name in listOf("../README.md", "sub/receipts.json", ".hidden.json", "receipts", "/etc/passwd")) {
            assertThrows<IllegalArgumentException>(name) { Vectors.path(name) }
        }
    }

    @Test
    fun `refuses duplicate keys at any depth`() {
        assertThrows<TollwayException> { StrictJson.parse("""{"a":1,"a":2}""") }
        assertThrows<TollwayException> { StrictJson.parse("""{"v":[{"b":1,"b":1}]}""") }
    }
}
