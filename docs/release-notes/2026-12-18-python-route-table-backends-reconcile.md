---
date: 2026-12-18
feature: Python SDK route table, Redis and Postgres backends, reconciliation and telemetry
scope: feat
packages: []
scenario-impact: none
---

# Python SDK route table, backends, reconciliation and telemetry

The Python SDK gains a route table (#418), Redis and PostgreSQL settlement caches and channel stores (#419), a reconciliation reader for Soroban transactions and channel state (#420) and OpenTelemetry spans and metrics (#421). Redis, PostgreSQL drivers and OpenTelemetry are optional: the code imports them when present, and `vegaforge-tollway[telemetry]` installs the OpenTelemetry API.

Before this merged, four things were changed because each could be abused or break on a supported Python:

- The PostgreSQL stores put their table name into SQL text with no check. They now accept only a plain identifier, optionally `schema.table`.
- The Soroban reader built its JSON request by pasting the transaction hash into a string, called blocking `urllib` from async code, and accepted any URL scheme (including `file://`). It now builds the body with `json.dumps`, checks that the hash is 64 hex characters, runs the call in a thread, and accepts only http and https.
- A stored value that was not a JSON object (a list, a number, text) was returned as an entry. It is now treated as absent.
- The tests called `asyncio.get_event_loop()`, which raises on Python 3.14.

The `# type: ignore` comments that hid the typing findings were removed by fixing the types.
