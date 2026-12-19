---
date: 2026-12-19
feature: Rust SDK policy loader IANA time zones and schema agreement checks
scope: feat
packages: [tollway-sdk]
scenario-impact: none
---

# Rust SDK policy loading follow-up

Completes the remaining #435 follow-up tracked by #555 in `tollway-sdk` policy loading: validates `budgets.timezone` as an IANA time zone (using the bundled IANA database), reports serde type errors with their failing JSON path, and adds a test that validates every policy in `spec/vectors/policy.json` against both the Rust loader and `packages/core/schema/policy.schema.json`.

Pull request: issue #555.
