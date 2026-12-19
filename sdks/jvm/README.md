# Tollway JVM SDK

Kotlin libraries for Java and Kotlin services: receipts, the policy engine and
a paying HTTP client held to the shared wire specification (`spec/`) and
conformance vectors (`spec/vectors/`). Layout, toolchain, Java API conventions
and dependency policy are in
[ADR-2026-12-19-jvm-sdk](../../docs/adr/ADR-2026-12-19-jvm-sdk.md).

Group `io.github.vegaforge`. Bytecode and API target JDK 17; the build runs on
JDK 21 (Temurin 21.0.10+7, as pinned in `mise.toml`).

## Modules

| Module | Purpose | Status |
| --- | --- | --- |
| `tollway-core` | Types, error codes, `BigInteger` amounts, RFC 8785, offer hashing, header codecs, receipts v1/v2 (Ed25519, ES256, key sets), policy loading and engine, model router. No I/O. | Every core and policy vector passes |
| `tollway-client` | 402 challenge parsing (x402 V2, MPP), offer checks, x402 `exact` on Stellar, policy holds, retries, receipt verification and binding; OkHttp interceptor and `java.net.http` wrapper | Pays x402; MPP challenges are read, not paid |
| `tollway-server` | Framework-agnostic paywall gate and facilitator client | Scaffold, #486 |
| `tollway-spring-boot-starter` | Spring Boot auto-configuration and `@Paid` | Scaffold, #487 |
| `tollway-ktor` | Ktor server plugin | Scaffold, #488 |
| `tollway-test-support` | Finds the repository root and strictly loads `spec/vectors/*.json` (not published) | Ready |

## Pay for an API from Java

```java
PolicyEngine policy = new PolicyEngine(PolicyLoader.load(Path.of("policy.json")));
TollwayPayer payer = TollwayPayer.builder()
        .network(StellarNetwork.TESTNET)
        .signer(KeypairX402Signer.fromSecretSeed(seedChars)) // or your own X402Signer (HSM, KMS)
        .policy(policy)
        .verifier(Ed25519Verifier.fromBase64Url(Map.of(keyId, publicKey)))
        .offerChecks(new OfferChecks(Map.of(usdc, BigInteger.valueOf(1_000_000))))
        .build();

OkHttpClient http = new OkHttpClient.Builder()
        .addInterceptor(new TollwayInterceptor(payer, result -> log.info("paid {}", result.getReceipt().getReceipt().getId())))
        .build();
```

With `java.net.http`, wrap the client instead:
`new TollwayHttpClient(HttpClient.newHttpClient(), payer).send(request, BodyHandlers.ofString())`.

What happens on a 402:

1. The challenge becomes one offer; terms that differ between x402 and MPP are refused.
2. Offer checks run (structure, network, allowed assets and payees, `maxAmount`), then the router.
3. The policy engine holds the spend, or the payment stops with `PolicyBlockedException` before anything is signed.
4. The Soroban authorization is signed and the request is resent with `PAYMENT-SIGNATURE`.
5. The receipt is verified and bound to the offer (amount, asset, payee, resource, network, model, settlement kind, payer, `issuedAt`). Only then is the hold committed.

A settlement that fails releases the hold. A refused receipt after settlement
throws `UnconfirmedSettlementException`, which carries the hold for the caller to
commit or release. Every failure is a `TollwayException` with a `code` from
`spec/errors.json`; the OkHttp interceptor wraps it in `TollwayPaymentException`.

The gate must name the resource as the agent requests it. Behind an adapter
that sees only the path, set the paywall's `resource` to the public URL, or the
receipt is refused as bound to another resource (the TypeScript client does the
same).

## Develop

```sh
./scripts/preflight.sh          # spotless, detekt, tests, then assemble
./scripts/preflight.sh --fast   # without assemble
./gradlew check                 # the same gates, directly
```

`./gradlew` is a script, not the usual jar: it downloads Gradle 9.9.4 and runs
it only if its SHA-256 matches `gradle/wrapper/gradle-wrapper.properties`.

Dependencies are locked in strict mode and every artifact's SHA-256 is in
`gradle/verification-metadata.xml`. After changing `gradle/libs.versions.toml`:

```sh
./gradlew resolveAndLockAll --write-locks
./gradlew --write-verification-metadata sha256 build
```

Opt-in tests:

- `TOLLWAY_JVM_INTEGRATION=1 ./gradlew :tollway-client:test` pays a real
  TypeScript gate settling through `tools/mock-facilitator`, served by
  `scripts/integration-gate.mjs`. Build `@vegaforge/tollway-core`,
  `@vegaforge/tollway-server` and `@vegaforge/tollway-adapter-express` first.
- `TOLLWAY_JVM_TESTNET=1 ./gradlew :tollway-client:test` signs a real transfer
  against Stellar testnet; with `TOLLWAY_TESTNET_URL` and
  `TOLLWAY_TESTNET_PAYER_SEED` it also pays that URL.

`scripts/generate-client-vectors.mjs` prints
`tollway-client/src/test/resources/client-vectors.json` from the TypeScript
client. From the repository root:

```bash
pnpm --filter @vegaforge/tollway-core --filter @vegaforge/tollway-client build
node sdks/jvm/scripts/generate-client-vectors.mjs > sdks/jvm/tollway-client/src/test/resources/client-vectors.json
pnpm exec biome format --write sdks/jvm/tollway-client/src/test/resources/client-vectors.json
```

Licensed under the Apache License 2.0; see [LICENSE](LICENSE) and the full text
at the repository root.
