# ADR for Dummies: JVM SDK

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-19
- **Technical ADR:** [ADR-2026-12-19-jvm-sdk](ADR-2026-12-19-jvm-sdk.md)

## The idea

Tollway gets a library for Java and Kotlin programs. A Java service can now check receipts, enforce spending rules, and pay for an API that answers "402 Payment Required", the same way the TypeScript client does, with every spend held against a budget until the payment is proven.

## What people see

1. A Java developer adds `io.github.vegaforge:tollway-client` and builds a payer with their Stellar network, a signing key and, optionally, a spending policy.
2. They add the payer to their HTTP client: one line for OkHttp, or a small wrapper around Java's built-in `HttpClient`.
3. When an API asks for payment, the payer checks the offer, asks the policy whether the spend is allowed and holds it, signs the Stellar payment, and sends the request again.
4. The API returns its answer with a signed receipt. The payer checks the signature and that the receipt is for exactly this payment. Only then is the held spend counted as final.
5. If something goes wrong, the developer gets an error with a clear code: blocked by policy, offer refused, payment outcome unknown, receipt refused.

## Important limitation

The server side is not here yet: a Java service cannot charge for its own API with this change. The Spring Boot and Ktor modules exist as empty shells so their layout is fixed; their own issues fill them. The client pays over x402 only; the MPP models are read from challenges but not paid.

## What changes

- New `sdks/jvm/` folder with the core library, the paying client, shells for the server, Spring Boot and Ktor modules, and shared test helpers.
- The build pins every dependency and checks each downloaded file against a recorded fingerprint, so nothing can change silently.
- Instead of the usual binary Gradle launcher, a readable script downloads Gradle and checks its fingerprint before running it, because the repository refuses binary files.
- One deliberate difference from the TypeScript client: spend becomes final only after the receipt checks out.

## What does not change

No TypeScript package, no app, no CI workflow and no payment behaviour of existing services.
