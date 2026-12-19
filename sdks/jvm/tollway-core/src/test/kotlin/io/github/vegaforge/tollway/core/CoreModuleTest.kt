package io.github.vegaforge.tollway.core

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class CoreModuleTest {
    @Test
    fun `names its artefact and spec version`() {
        assertEquals("tollway-core", CoreModule.ARTIFACT_ID)
        assertEquals("0.1.0", CoreModule.SPEC_VERSION)
    }
}
