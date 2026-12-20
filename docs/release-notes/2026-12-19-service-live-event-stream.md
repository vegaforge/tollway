---
date: 2026-12-19
feature: The live event stream moves into the service, scoped per tenant, and the dashboard's anomalies, overview and receipts views update live
scope: feat
packages: [@vegaforge/tollway-service]
scenario-impact: none
---

# Tenant-scoped live event stream

Follow-up to #304, closing #358.

The dashboard's live updates now come from `@vegaforge/tollway-service` itself. `GET /v1/events/stream` is an ordinary `/v1` route: it takes a tenant API key with the `read` scope and streams only that key's org and project. The separate `apps/tollway-service` app (`@vegaforge/tollway-live-service`), its single shared API key, and its `@hono/node-server` dependency are gone.

What a user sees:

- The Anomalies page and the Overview's anomalies strip prepend a `budget.warning` as it fires, and refetch the first page when an `anomaly.detected` arrives. Later pages do not move.
- The Overview refetches its figures when a receipt is created or a channel opens or closes, keeping the current figures on screen meanwhile.
- The Receipts, Anomalies and Overview views show the stream status badge.
- A budget warning whose source did not report a warning line reads "X of Y used." instead of showing a made-up percentage.

Operators point the dashboard's `SERVICE_URL` at the service (default now `http://localhost:8787`) and set `SERVICE_API_KEY` to a tenant key with the `read` scope.

Technical shape: `liveEventsModule()` reads per-tenant buffers from a `LiveEventHub` (`createLiveEventHub`) held in the service context. The service publishes newly stored receipts and stream-typed ingested events into the caller's tenant, validating each payload against the stream schema first. Replaying the buffer on a fresh connection stays the default and can be turned off with `replayOnConnect: false`.

The port also fixes four stream defects from #304: a `?types=` filter stopped heartbeats after the first filtered-out event; a client that fell behind the buffer while connected got neither events nor a `reset`; a `Last-Event-ID` from before a restart was treated as current, so the client missed events (ids now carry a per-process epoch, and any id from another epoch resets the client); and a new event could wait up to 15 seconds for the next poll. Publishing now wakes the stream.
