# Pay a channel route with one cumulative voucher

1. Run `MOCK_MODE=true pnpm --filter @vegaforge/tollway-demo start -- mpp-channel`.
   The demo prints a row for the channel route and
   `Receipt signature valid: true`.
2. The receipt names model `mpp-channel`, and its settlement is a
   `channel-commitment` with sequence `1`. The mock handler does not use a live
   channel or RPC.
3. The scenario is automated in
   `apps/demo/src/scenarios/mpp-channel.test.ts` and runs through `all-models`
   in CI.
