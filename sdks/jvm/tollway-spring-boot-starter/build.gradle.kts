// Scaffold only: it builds and is tested so the layout is fixed. #487 adds
// the Spring Boot auto-configuration and @Paid for MVC and WebFlux; docs/adr/ADR-2026-12-19-jvm-sdk.md.
dependencies {
    api(project(":tollway-server"))
}
