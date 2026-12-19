package io.github.vegaforge.tollway.server

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class ServerModuleTest {
    @Test
    fun `names its artefact and spec version`() {
        assertEquals("tollway-server", ServerModule.ARTIFACT_ID)
        assertEquals("0.1.0", ServerModule.SPEC_VERSION)
    }
}
