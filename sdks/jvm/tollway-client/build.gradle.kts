// The paying client: challenge parsing, option selection, policy admission,
// x402 Stellar settlement, receipt verification and binding, with an OkHttp
// interceptor and a java.net.http.HttpClient wrapper.
plugins {
    alias(libs.plugins.kotlin.serialization)
}

dependencies {
    api(project(":tollway-core"))
    api(libs.okhttp)
    api(libs.stellar.sdk)
    constraints {
        api(libs.okhttp.sse) {
            because("stellar-sdk asks for okhttp-sse 4.x; the runtime carries one OkHttp major")
        }
    }
    testImplementation(project(":tollway-test-support"))
    testImplementation(libs.okhttp.mockwebserver)
}
