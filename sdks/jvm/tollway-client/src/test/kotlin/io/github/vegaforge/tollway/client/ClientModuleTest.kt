package io.github.vegaforge.tollway.client

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class ClientModuleTest {
    @Test
    fun `names its artefact and spec version`() {
        assertEquals("tollway-client", ClientModule.ARTIFACT_ID)
        assertEquals("0.1.0", ClientModule.SPEC_VERSION)
    }
}
