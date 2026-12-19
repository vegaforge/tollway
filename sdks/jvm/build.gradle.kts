// Conventions shared by every module: Kotlin/JVM target, strict compiler
// settings, formatting (Spotless + ktlint), static analysis (detekt), tests
// (JUnit Platform) and dependency locking. See
// docs/adr/ADR-2026-12-19-jvm-sdk.md.

import io.gitlab.arturbosch.detekt.Detekt
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.dsl.KotlinJvmProjectExtension

plugins {
    // The JVM attribute rules, so the root can resolve sdkRuntime below.
    `java-base`
    alias(libs.plugins.kotlin.jvm) apply false
    alias(libs.plugins.kotlin.serialization) apply false
    alias(libs.plugins.spotless)
    alias(libs.plugins.detekt) apply false
}

val catalog = libs
val targetJdk = 17

dependencyLocking {
    lockAllConfigurations()
    lockMode.set(LockMode.STRICT)
}

// Everything an application pulls in with the published modules. Its lock
// state is sdks/jvm/gradle.lockfile, the file CI keys its Gradle cache on, so
// the key changes whenever any module's runtime dependencies do.
val sdkRuntime: Configuration by configurations.creating {
    isCanBeConsumed = false
    isCanBeResolved = true
    attributes {
        attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage.JAVA_RUNTIME))
        attribute(Category.CATEGORY_ATTRIBUTE, objects.named(Category.LIBRARY))
        attribute(LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE, objects.named(LibraryElements.JAR))
        attribute(Bundling.BUNDLING_ATTRIBUTE, objects.named(Bundling.EXTERNAL))
        attribute(TargetJvmVersion.TARGET_JVM_VERSION_ATTRIBUTE, targetJdk)
    }
}

dependencies {
    listOf("tollway-core", "tollway-client", "tollway-server", "tollway-ktor", "tollway-spring-boot-starter").forEach {
        sdkRuntime(project(":$it"))
    }
}

tasks.register("resolveAndLockAll") {
    description = "Resolves every configuration so --write-locks records all of them."
    val resolvable = configurations.filter { it.isCanBeResolved }
    doFirst {
        require(gradle.startParameter.isWriteDependencyLocks) { "run resolveAndLockAll with --write-locks" }
    }
    doLast {
        resolvable.forEach { it.resolve() }
    }
}

spotless {
    kotlinGradle {
        target("*.gradle.kts")
        ktlint(catalog.versions.ktlint.get())
    }
}

subprojects {
    apply(plugin = "org.jetbrains.kotlin.jvm")
    apply(plugin = "com.diffplug.spotless")
    apply(plugin = "io.gitlab.arturbosch.detekt")
    apply(plugin = "java-library")

    // Every resolvable configuration is locked, and a configuration without
    // lock state fails the build. Refresh with
    // `./gradlew resolveAndLockAll --write-locks`.
    dependencyLocking {
        lockAllConfigurations()
        lockMode.set(LockMode.STRICT)
    }

    tasks.register("resolveAndLockAll") {
        description = "Resolves every configuration so --write-locks records all of them."
        val resolvable = configurations.filter { it.isCanBeResolved }
        doFirst {
            require(gradle.startParameter.isWriteDependencyLocks) { "run resolveAndLockAll with --write-locks" }
        }
        doLast {
            resolvable.forEach { it.resolve() }
        }
    }

    extensions.configure<JavaPluginExtension> {
        sourceCompatibility = JavaVersion.toVersion(targetJdk)
        targetCompatibility = JavaVersion.toVersion(targetJdk)
        withSourcesJar()
    }

    tasks.withType<JavaCompile>().configureEach {
        options.release.set(targetJdk)
        options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
    }

    extensions.configure<KotlinJvmProjectExtension> {
        // Public API must be declared on purpose: visibility and return types.
        explicitApi()
        compilerOptions {
            jvmTarget.set(JvmTarget.fromTarget(targetJdk.toString()))
            allWarningsAsErrors.set(true)
            freeCompilerArgs.addAll(
                "-Xjdk-release=$targetJdk",
            )
        }
    }

    dependencies {
        "testImplementation"(platform(catalog.junit.bom))
        "testImplementation"(catalog.junit.jupiter)
        "testRuntimeOnly"(catalog.junit.platform.launcher)
    }

    tasks.withType<Test>().configureEach {
        useJUnitPlatform()
        // Tests read the shared vectors from <repo>/spec/vectors.
        systemProperty("tollway.repoRoot", rootDir.resolve("../..").canonicalPath)
        testLogging {
            events("failed")
            exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        }
    }

    extensions.configure<com.diffplug.gradle.spotless.SpotlessExtension> {
        kotlin {
            target("src/**/*.kt")
            ktlint(catalog.versions.ktlint.get())
        }
        java {
            target("src/**/*.java")
            palantirJavaFormat()
        }
        kotlinGradle {
            target("*.gradle.kts")
            ktlint(catalog.versions.ktlint.get())
        }
    }

    extensions.configure<io.gitlab.arturbosch.detekt.extensions.DetektExtension> {
        toolVersion =
            catalog.versions.detekt
                .asProvider()
                .get()
        config.setFrom(rootProject.file("config/detekt/detekt.yml"))
        buildUponDefaultConfig = true
        allRules = false
        parallel = true
    }

    tasks.withType<Detekt>().configureEach {
        jvmTarget = targetJdk.toString()
        reports {
            html.required.set(false)
            xml.required.set(false)
            sarif.required.set(false)
            md.required.set(false)
        }
    }

    // detekt runs on its own classpath with the compiler it was built against.
    configurations.matching { it.name == "detekt" }.configureEach {
        resolutionStrategy.eachDependency {
            if (requested.group == "org.jetbrains.kotlin") {
                useVersion(
                    catalog.versions.detekt.kotlin
                        .get(),
                )
            }
        }
    }

    tasks.named("check") {
        dependsOn("spotlessCheck", "detekt")
    }
}
