package io.github.vegaforge.tollway.ktor

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class KtorModuleTest {
    @Test
    fun `names its artefact and spec version`() {
        assertEquals("tollway-ktor", KtorModule.ARTIFACT_ID)
        assertEquals("0.1.0", KtorModule.SPEC_VERSION)
    }
}
