// The JVM SDK build. Module layout: docs/adr/ADR-2026-12-19-jvm-sdk.md.
pluginManagement {
    repositories {
        gradlePluginPortal()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        mavenCentral()
    }
    components {
        // ktlint-cli 1.8.0, the latest, asks for logback 1.3.16, which OSV
        // lists under GHSA-qqpg-mvqg-649v, GHSA-p47f-322f-whfh and
        // GHSA-jhq6-gfmj-v8fx (fixed in 1.5.34). ktlint only formats sources
        // and never ships, but the build still resolves the fixed release.
        withModule("com.pinterest.ktlint:ktlint-cli") {
            allVariants {
                withDependencies {
                    filter { it.group == "ch.qos.logback" }.forEach { it.version { require("1.5.34") } }
                }
            }
        }
    }
}

rootProject.name = "tollway-jvm"

include(
    "tollway-test-support",
    "tollway-core",
    "tollway-client",
    "tollway-server",
    "tollway-ktor",
    "tollway-spring-boot-starter",
)
