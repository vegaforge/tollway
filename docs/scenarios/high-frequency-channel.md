# Send hundreds of channel vouchers and close once on chain

1. Run `MOCK_MODE=true pnpm --filter @vegaforge/tollway-demo start -- high-frequency`.
   The demo opens one channel, sends 500 off-chain vouchers through the gated
   route and closes the channel once. It prints
   `Payments: 500, on-chain transactions: 2 (1 open, 1 close)` and
   `Receipts valid: true`.
2. Every voucher goes through the real Express adapter and gate, returning a
   `channel-commitment` receipt with sequence `1` to `500`. The demo-local
   offline adapter counts the one open and the one close; signing a commitment
   is off chain and is not counted.
3. The scenario is automated in
   `apps/demo/src/scenarios/high-frequency.test.ts` and runs in CI in mock
   mode.
