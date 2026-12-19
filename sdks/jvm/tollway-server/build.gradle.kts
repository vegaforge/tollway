// Scaffold only: it builds and is tested so the layout is fixed. #486 adds
// the framework-agnostic paywall gate and facilitator client; docs/adr/ADR-2026-12-19-jvm-sdk.md.
dependencies {
    api(project(":tollway-core"))
}
