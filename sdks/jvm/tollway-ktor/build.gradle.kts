// Scaffold only: it builds and is tested so the layout is fixed. #488 adds
// the Ktor server plugin; docs/adr/ADR-2026-12-19-jvm-sdk.md.
dependencies {
    api(project(":tollway-server"))
}
