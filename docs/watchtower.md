# Channel watchtower

`createChannelWatchtower` watches one-way MPP channels for `close_start` and
settles the latest accepted voucher before the refund window closes.

## Wiring

Use the production adapters:

```ts
import {
  assertWatchtowerRefundWindow,
  createChannelSettlerWatchSettlement,
  createChannelStoreWatchRegistry,
  createChannelWatchtower,
  createStellarChannelWatchRpc,
} from "@vegaforge/tollway-server";

const watchtower = createChannelWatchtower({
  registry: createChannelStoreWatchRegistry(channelStore),
  settlement: createChannelSettlerWatchSettlement(channelSettler),
  rpc: createStellarChannelWatchRpc(),
  network: "testnet",
  rpcUrl,
  intervalMs: 30_000,
  safetyMarginLedgers: 12,
  maxConcurrentWatchers: 50,
  cursors: cursorMap, // per-channel cursor store
  onDispute(dispute) { /* settled before close */ },
  onLoss(loss) { /* needs operator action */ },
  onError(error, channelId) { /* RPC/settlement error */ },
});
```

`cursorMap` must implement `get(channelId)` / `set(channelId, ledger)` so each
channel resumes from its own last processed ledger after restart.

## RPC cost

Bound cost by setting `maxConcurrentWatchers`. The watchtower starts live
`watchChannel` loops for the first N channels and relies on the periodic sweep
for the rest. This keeps RPC polling bounded when many channels are open.
Choose a cap based on RPC rate limits and `intervalMs`.

## Registration rule

Channels must leave time to react. Enforce the same rule at registration:

```ts
assertWatchtowerRefundWindow({
  channelId,
  refundWaitingPeriod,
  intervalMs,
  safetyMarginLedgers,
});
```

`createMppChannelHandler` also enforces this when configured with
`watchtower: { intervalMs, safetyMarginLedgers }`.

## Alerts

- `onDispute`: watchtower settled the latest voucher before close became
  effective. Includes channel, ledger window, settled amount and tx hash.
- `onLoss` (`already-effective`): close was already effective when detected;
  no settlement was submitted.
- `onLoss` (`settlement-failed`): settlement did not succeed before the safety
  margin deadline. Operator should inspect the channel and settle manually.
- `onError`: RPC or unexpected error while watching/settling a channel.

## Testnet run (opt-in)

```bash
TOLLWAY_TESTNET=1 \
TOLLWAY_WATCHTOWER_FUNDER_SECRET=S... \
TOLLWAY_WATCHTOWER_RECIPIENT_SECRET=S... \
TOLLWAY_RPC_URL=https://soroban-testnet.stellar.org \
pnpm --filter @vegaforge/tollway-server test -- --run src/channel-watchtower.testnet.test.ts
```

The test opens a channel, starts a close as funder, and asserts the watchtower
settles before the close becomes effective.

## Registration enforcement

When creating the MPP channel handler, pass `watchtower: { intervalMs, safetyMarginLedgers }`
to reject channel registrations whose refund window is too short for the configured watchtower.
