# ADR: JVM SDK layout, toolchain and API shape for Java callers

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-19
- **Issue:** #482 (with #483, #484 and #485, which fill `tollway-core` and `tollway-client`)
- **Scope:** Adds `sdks/jvm/` and this ADR pair, a release note and a row in `sdks/README.md`. No `packages/*`, `apps/*`, `.github/` or `scripts/` file changes; CI already runs `sdks/jvm/scripts/preflight.sh` through `scripts/sdk-preflight.sh --language jvm` (job `sdk-jvm` in `.github/workflows/ci.yml`).

## Context

Tollway's reference implementation is TypeScript (`packages/core`, `packages/client`, `packages/server`). Wave 12 adds SDKs in Python, Rust, Go, JVM and .NET held to the same wire specification (`spec/`) and conformance vectors (`spec/vectors/*.json`). The JVM is where most enterprise paid APIs run (Spring Boot, Ktor), and most of that code is Java, so the SDK must be pleasant to call from Java even though it is written in Kotlin.

Facts this decision rests on:

- CI already has a `sdk-jvm` job: Temurin `21.0.10+7`, a Gradle cache keyed on `sdks/jvm/gradle.lockfile`, and `bash scripts/sdk-preflight.sh "$PWD" --language jvm`, which runs `sdks/jvm/scripts/preflight.sh` when it is executable. `mise.toml` pins the same JDK.
- The pull request security gate (`scripts/security/scan_diff.py`, check `binary`) refuses zip archives, and a `gradle-wrapper.jar` is a zip archive.
- OSV scans every lockfile in the tree, Gradle lockfiles and `gradle/verification-metadata.xml` included, and no scanner exception may be added (AGENTS.md).
- The TypeScript client commits a policy hold before it checks the receipt (`packages/client/src/index.ts`, "This comes before the receipt is checked"). Issue #485 asks for the opposite order.

## Decision

1. **Modules.** One Gradle build in `sdks/jvm/`, Kotlin DSL, with these modules:
   - `tollway-core`: types, the error catalogue (`spec/errors.json`), `BigInteger` amounts, RFC 8785 canonical JSON, offer hashing, header codecs, receipts v1/v2 with Ed25519 and ES256 and key sets, policy loading and the policy engine, and the model router. No I/O; one runtime dependency, `kotlinx-serialization-json`.
   - `tollway-client`: the paying client. Challenge parsing (x402 V2 and MPP `WWW-Authenticate: Payment`), offer checks, the x402 `exact` scheme on Stellar, the payer with policy holds and retries, receipt verification and binding, an OkHttp interceptor and a `java.net.http.HttpClient` wrapper. Adds OkHttp and `network.lightsail:stellar-sdk`.
   - `tollway-server`, `tollway-spring-boot-starter`, `tollway-ktor`: scaffolds that build and test today so the layout is fixed; #486, #487 and #488 fill them.
   - `tollway-test-support` (never published): finds the repository root and loads `spec/vectors/*.json` strictly, refusing duplicate keys at any depth. Vectors are read in place, never copied.
2. **Coordinates.** Group `io.github.vegaforge`, artifacts named as the modules, packages `io.github.vegaforge.tollway.{core,client,server,spring,ktor}`. Each module exposes `ARTIFACT_ID` and the `SPEC_VERSION` it implements.
3. **Toolchain.** Kotlin `2.5.0`. Bytecode and platform API target **JDK 17** (`jvmTarget = 17`, `-Xjdk-release=17`, `javac --release 17`), so a Java 17 service can use the SDK and nothing newer than the 17 API can slip in. The build runs on Temurin **21.0.10+7**, the version CI and `mise.toml` pin. Gradle `9.9.4`.
4. **Java callers.**
   - `explicitApi()` and `allWarningsAsErrors`: every public declaration states its visibility and type on purpose.
   - Kotlin nullability is the contract: a nullable parameter or return is `@Nullable` to Java, everything else `@NotNull`. No platform types cross the public API.
   - Factories and helpers are `@JvmStatic`, optional parameters `@JvmOverloads`, constants `const` or `@JvmField`. Callbacks are `fun interface`s, so Java passes lambdas. Settings with many options use a builder (`TollwayPayer.builder()`).
   - No Kotlin-only types in public signatures: no `Result`, no `suspend`, no `kotlin.time`. Amounts are `java.math.BigInteger`, time is `java.time` with an injected `Clock`.
   - Errors are unchecked: `TollwayException` with a `code` from `TollwayErrorCode`, whose `wire` value is the `spec/errors.json` string. Subclasses carry typed detail (`PolicyBlockedException.rule`, `ReceiptOfferMismatchException.field`, `SettlementOutcomeException.kind`). Java tests call the core and client APIs (`JavaInteropTest`, `ClientJavaInteropTest`).
   - The OkHttp interceptor throws `TollwayPaymentException`, an `IOException` wrapping the `TollwayException`, because OkHttp expects interceptors to fail with `IOException`.
5. **Blocking, not coroutines.** Public APIs are blocking and thread-safe; there is no `kotlinx-coroutines` dependency. Most JVM services are thread-per-request (servlet, Spring MVC) or wrap blocking calls already; a coroutine caller uses `withContext(Dispatchers.IO)`. A suspend adapter belongs in `tollway-ktor` (#488) if Ktor needs one. The policy engine guards every operation with one lock, so concurrent holds cannot overspend (100 concurrent reservations against a budget for 10 hold exactly 10).
6. **JSON and crypto.** `kotlinx-serialization-json`'s `JsonElement` tree, no reflection and no generated serializers, behind a strict parser (`StrictJson`) that refuses duplicate keys and keeps numbers exact. Ed25519 and ES256 use the JDK providers (`java.security`), no third-party crypto in core.
7. **Paying client order.** Offer checks, then routing, then a policy hold, then signing. A settlement failure releases the hold, as in TypeScript. The hold is committed **only after the receipt verifies and binds to the offer** (#485). If a settled payment's receipt is refused, the payer neither commits nor releases: `UnconfirmedSettlementException` carries the reservation and the caller decides; left alone it expires with the engine's reservation TTL. This is the one intended difference from `packages/client`.
8. **x402 on Stellar.** The `exact` scheme is ported from `@x402/stellar` 2.31.0 (`ExactStellarScheme.createPaymentPayload`) onto java-stellar-sdk 6.1.0 with a pluggable `X402Signer`. The payload must equal the TypeScript client's byte for byte; `scripts/generate-client-vectors.mjs` records it from the public TypeScript APIs. Keys, seeds and signed payloads are never logged; `KeypairX402Signer.toString()` names only the address.
9. **Dependency policy.**
   - Repositories: Maven Central and the Gradle Plugin Portal only; `FAIL_ON_PROJECT_REPOS` stops a module adding another.
   - Every version is in `gradle/libs.versions.toml`.
   - Every resolvable configuration is locked in strict mode (a configuration without lock state fails). The root `sdkRuntime` configuration resolves what an application pulls in with the published modules, so `sdks/jvm/gradle.lockfile`, CI's cache key, changes whenever a runtime dependency does.
   - `gradle/verification-metadata.xml` holds the SHA-256 of every artifact the build and its tools resolve; a mismatch fails the build.
   - Runtime dependencies and why: `kotlinx-serialization-json` (JSON tree), `okhttp` (HTTP front end and the Stellar SDK's transport), `stellar-sdk` (XDR, Soroban RPC, authorization signing). `okhttp-sse` is constrained to the OkHttp version so one OkHttp major ships. Test only: JUnit, `mockwebserver3`. Tooling: Spotless (ktlint, palantir-java-format), detekt.
   - detekt 1.23.8 runs on the Kotlin 2.0.21 compiler it was built for; its classpath is pinned to that version.
   - ktlint-cli 1.8.0 (the latest) asks for logback 1.3.16, which OSV lists (GHSA-qqpg-mvqg-649v, GHSA-p47f-322f-whfh, GHSA-jhq6-gfmj-v8fx). A component metadata rule in `settings.gradle.kts` resolves logback 1.5.34, the fixed release, instead. No scanner exception.
   - A new dependency means a catalog entry, `./gradlew resolveAndLockAll --write-locks`, `./gradlew --write-verification-metadata sha256 build`, and a clean OSV result.
10. **Gradle without a committed jar.** `sdks/jvm/gradlew` is a reviewable bash script instead of `gradle-wrapper.jar`. It downloads the distribution named in `gradle/wrapper/gradle-wrapper.properties`, refuses it unless its SHA-256 equals `distributionSha256Sum`, unpacks it under `~/.gradle/wrapper/dists` and runs it. Nothing downloaded runs before the checksum matches. There is no `gradlew.bat`; Windows contributors use WSL or an installed Gradle 9.9.4.
11. **Gates.** `./gradlew check` runs `spotlessCheck` (ktlint, palantir-java-format), `detekt` with zero allowed issues, and the tests. `sdks/jvm/scripts/preflight.sh` runs `check`, then `assemble` unless `--fast`.
12. **Tests that reach outside the JVM are opt-in.** `TOLLWAY_JVM_INTEGRATION=1` runs the client against a real TypeScript gate (`createPaywall` behind `expressPaywall`) settling through `tools/mock-facilitator`, served by `sdks/jvm/scripts/integration-gate.mjs`. `TOLLWAY_JVM_TESTNET=1` signs a real transfer that the public Soroban testnet RPC simulates, and pays `TOLLWAY_TESTNET_URL` when it and `TOLLWAY_TESTNET_PAYER_SEED` are set.

## Diagram

```mermaid
flowchart TD
    vectors[spec/vectors/*.json] -->|strict load at test time| support[tollway-test-support]
    tsvectors[scripts/generate-client-vectors.mjs] -->|client-vectors.json| client
    support --> core
    core[tollway-core<br/>types, errors, receipts, policy, router<br/>no I/O]
    core --> client[tollway-client<br/>challenges, x402 exact, payer,<br/>OkHttp + java.net.http]
    core --> server[tollway-server #486]
    server --> spring[tollway-spring-boot-starter #487]
    server --> ktor[tollway-ktor #488]
    client --> gates[spotless, detekt, tests]
    core --> gates
    gates --> preflight[sdks/jvm/scripts/preflight.sh]
    preflight --> root[scripts/sdk-preflight.sh --language jvm]
```

```mermaid
sequenceDiagram
    participant App as Java app
    participant Payer as TollwayPayer
    participant Policy as PolicyEngine
    participant Gate as Paid API
    participant RPC as Soroban RPC
    App->>Gate: GET /quotes
    Gate-->>Payer: 402 PAYMENT-REQUIRED
    Payer->>Payer: offer, offer checks, router
    Payer->>Policy: reserve(intent)
    Policy-->>Payer: hold (or policy-blocked)
    Payer->>RPC: getLatestLedger, simulate, sign auth, simulate
    Payer->>Gate: GET /quotes + PAYMENT-SIGNATURE
    Gate-->>Payer: 200 + TOLLWAY-RECEIPT
    Payer->>Payer: verify receipt, bind to offer
    Payer->>Policy: commit(hold)
    Payer-->>App: paid response
```

## Consequences

- Java and Kotlin services get one SDK with Java-shaped signatures; Kotlin callers lose nothing.
- Blocking APIs keep the dependency set small and the behaviour easy to reason about; coroutine users add one `withContext`.
- Strict locks plus checksums mean any dependency change shows up in review as a lockfile and metadata diff. The cost is a relock and a metadata refresh for every upgrade.
- The jar-free wrapper is unusual: IDEs that import the project use the same distribution, but `gradlew.bat` users have none.
- A receipt refused after settlement leaves a hold for the caller to resolve, where TypeScript would already have committed it. The JVM never counts an unverified receipt as spend, and never forgets a payment that may have moved money.
- Client vectors are generated from the TypeScript client rather than taken from `spec/vectors/`, because the spec does not yet carry challenge, router or x402 payload vectors. When it does, the client tests should switch to them.

## Alternatives considered

- **Java instead of Kotlin.** More verbose for the data-heavy core, and Kotlin's nullability gives Java callers annotations for free. Kotlin with `explicitApi` and the `@Jvm*` annotations reaches the same Java surface.
- **Coroutines first, with blocking bridges.** Puts `kotlinx-coroutines` on every Java classpath and makes the blocking path the second-class one, for the minority of callers who run coroutines.
- **Jackson or Moshi.** Reflection or annotation-processing based, and neither refuses duplicate keys or keeps numbers exact without custom code. The JSON tree plus `StrictJson` already does what the vectors require.
- **BouncyCastle in core.** Ed25519 and ES256 are in the JDK since 15; one fewer dependency in the part every module uses.
- **The standard `gradle-wrapper.jar`.** Refused by the security gate as an archive; adding an allowlist entry is a scanner exception, which AGENTS.md forbids.
- **Committing the hold before the receipt check, as TypeScript does.** Rejected by #485's acceptance criteria; it counts spend on an unverified receipt.
- **A JVM-specific Gradle lockfile per module only.** CI keys its cache on `sdks/jvm/gradle.lockfile`, which would not exist; the root `sdkRuntime` configuration gives that file real content.

## Verification

- `cd sdks/jvm && ./gradlew check`: spotless, detekt, and every test: 137 conformance vectors, 69 policy vectors, 44 challenge and router vectors from the TypeScript client, the x402 payload byte-equality test, the payer flow tests, and the Java interop tests.
- `./scripts/preflight.sh` runs `sdks/jvm/scripts/preflight.sh`.
- Red runs recorded during the work: removing the engine lock lets 32 of 100 concurrent reservations through a budget for 10; committing the hold before the receipt check fails the receipt-binding test; a changed checksum in `verification-metadata.xml` fails dependency verification.
- `TOLLWAY_JVM_INTEGRATION=1 ./gradlew :tollway-client:test` after `pnpm --filter @vegaforge/tollway-core --filter @vegaforge/tollway-server --filter @vegaforge/tollway-adapter-express build`.
- `TOLLWAY_JVM_TESTNET=1 ./gradlew :tollway-client:test` against Stellar testnet.
