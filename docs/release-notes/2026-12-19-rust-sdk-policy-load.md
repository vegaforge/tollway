---
date: 2026-12-19
feature: Rust SDK loads policy files with strict key and field validation and reports the JSON path of each problem
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK policy loading

`sdks/rust` gains a `policy_load` module (#435). It reads a policy file, migrates the legacy unversioned shape to version 1, refuses any unknown key at its own path, checks each field the way `policy-schema.ts` does, and returns a typed policy or a list of issues with their paths. Read, JSON and validation failures are reported as separate kinds.

Not done: IANA time zones (only `UTC` is accepted, and every other zone is refused at `budgets.timezone` until the database is chosen), the agreement test against `packages/core/schema/policy.schema.json`, and path reporting for type errors. The existing `policy` module, used for the simulate path, is unchanged.

The crate's CI gates have not been run on this change.
