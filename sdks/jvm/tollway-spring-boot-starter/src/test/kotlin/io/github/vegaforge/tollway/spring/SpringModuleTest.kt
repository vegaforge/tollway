package io.github.vegaforge.tollway.spring

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class SpringModuleTest {
    @Test
    fun `names its artefact and spec version`() {
        assertEquals("tollway-spring-boot-starter", SpringModule.ARTIFACT_ID)
        assertEquals("0.1.0", SpringModule.SPEC_VERSION)
    }
}
