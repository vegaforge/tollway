---
date: 2026-12-19
feature: Rust SDK policy loader IANA time zones and serde error paths
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK policy loading follow-up

`tollway-sdk` policy loading now validates `budgets.timezone` as an IANA time
zone using the bundled database in `jiff`, and reports serde type errors with
the failing JSON path. The policy vector test no longer skips non-UTC zones.

The JSON Schema agreement test from #563 is not included because it needs an
undeclared `jsonschema` dependency; that work stays in #555.

This reworks #563 for #555. The remaining Rust policy and challenge work stays
open in #556, #557 and #558.
