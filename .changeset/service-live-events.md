---
"@vegaforge/tollway-service": minor
---

Serve the live event stream from the service, scoped per tenant (#358).

- Adds `liveEventsModule()` for `GET /v1/events/stream` (`read` scope), mounted by the `tollway-service` binary. Each tenant has its own bounded buffer and id sequence, so a stream never carries another tenant's events. Stream ids are `<epoch>-<n>` with a random epoch per hub, so a `Last-Event-ID` from before a restart resets the client instead of skipping events.
- Adds `createLiveEventHub`, the `LiveEventHub` interface, `publishLiveEvent`, `liveEventTypes` and `liveEventDataSchemas`. `createService` accepts a `liveEvents` hub and exposes it to modules as `context.liveEvents`.
- Receipts stored for the first time by `POST /v1/receipts` and `POST /v1/ingest` are published as `receipt.created`, and stream-typed events from `POST /v1/ingest` are published too, except `receipt.created`, so an unverified receipt never reaches the stream. `verifyAndStoreReceipts` takes an optional `onStored` callback.
- `liveEventsModule({ replayOnConnect })` makes replaying the buffer on a fresh connection configurable; it stays on by default.
