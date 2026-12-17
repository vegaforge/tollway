---
date: 2026-12-17
feature: Read installed smart-account spending limits over Soroban RPC
scope: feat
packages: ["@vegaforge/tollway-client", "@vegaforge/tollway-core"]
scenario-impact: none
---

# Read installed smart-account spending limits over Soroban RPC

An operator can now check that the spending limit on an OpenZeppelin smart account is at least as strict as the Tollway policy, without writing a reader (#295).

## What changed

- **`createSorobanSmartAccountPolicyReader`** in `@vegaforge/tollway-client` reads the context rule and its spending limit by simulation. It signs and submits nothing. It checks the rules the caller names, and no others.
- **Fixed: the checker had window length reversed.** `checkSmartAccountPolicy` called a shorter window stronger. The limit is rolling, so the same limit over fewer ledgers permits more spend. A shorter window is now weaker and a longer one stronger. Rerun any check that relied on the old result.
- **Docs** name the OpenZeppelin version the mapping was checked against, v0.8.0, and say that `@x402/stellar` 2.31 cannot pay from a `C...` account.

## Not covered

- The unit tests use replies encoded from the v0.8.0 struct definitions, not replies recorded from a deployed account. The testnet test is opt-in and has not been run.
- The planner still applies one daily budget to every token, because the policy format has no per-asset budgets.
