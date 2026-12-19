# ADR for Dummies: Committed OpenAPI contract

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-19
- **Technical ADR:** [ADR-2026-12-19-openapi-contract](ADR-2026-12-19-openapi-contract.md)

## The idea

The service already describes its own HTTP API. This change saves that description in the repository, so someone writing a client in Python or Go can read it without starting a Tollway server. A test makes sure the saved description and the real routes stay the same.

## What people see

1. A developer opens `packages/service/openapi.json` and sees every route, request, response, error and key scheme.
2. The developer points a client generator at that file.
3. A contributor changes a route and runs the generator; if they forget, CI fails.
4. The service docs page links the saved file and the live `/openapi.json` endpoint.

## Important limitation

This does not generate client SDKs and does not change how the service authorizes or answers requests. It also does not describe routes from packages outside the service unless the service mounts them.

## What changes

A generated JSON file, a generator, route and response contract tests, a pinned OpenAPI linter in CI, and a docs link.

## What does not change

The runtime service, payment flow, existing TypeScript clients, and the JSON Schemas published by #396.
