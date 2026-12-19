// Pure, I/O-free core: types, errors, amounts, RFC 8785 canonical JSON, offer
// hashing, header codecs, receipts and the policy engine.
plugins {
    alias(libs.plugins.kotlin.serialization)
}

dependencies {
    api(libs.kotlinx.serialization.json)
    testImplementation(project(":tollway-test-support"))
}
