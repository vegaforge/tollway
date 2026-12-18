# ADR for Dummies: Python SDK layout

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-17
- **Technical ADR:** [ADR-2026-12-17-python-sdk](ADR-2026-12-17-python-sdk.md)

## The idea

We are giving Python developers a Tollway SDK in the same way TypeScript
developers have one. This first step only sets up the folder, the tools that
check it, and the rules for where code will go. It does not yet charge anyone.

## What people see

1. A developer installs `vegaforge-tollway` and writes `import tollway`.
2. They can ask the package for its version, and the SDK's own test passes.
3. Before they push code, one command checks formatting, lint, types and tests.
4. When later issues add receipts and gates, the new code goes in the folders
   this decision names, so it lands in the same place every time.

## Important limitation

This is an empty, fully checked SDK. There is no receipt, policy or payment
feature yet. Tests read shared examples from the repository, so the SDK never
carries its own stale copy.

## What changes

A new `sdks/python/` directory, a pinned lockfile, an ADR pair, and a
CODEOWNERS line.

## What does not change

No TypeScript package, no app, no payment behaviour and no CI approval rule.
