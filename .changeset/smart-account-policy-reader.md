---
"@vegaforge/tollway-client": minor
"@vegaforge/tollway-core": patch
---

Read installed smart-account spending limits through Soroban RPC simulation (#295).

- Adds `createSorobanSmartAccountPolicyReader` to `@vegaforge/tollway-client`, for use with `checkSmartAccountPolicy`.
- `checkSmartAccountPolicy` now reports a shorter rolling window as weaker and a longer one as stronger. It had the two reversed.
