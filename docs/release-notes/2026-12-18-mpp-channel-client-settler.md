---
date: 2026-12-18
feature: MPP channel client settler that opens channels on demand and pays by voucher
scope: feat
packages: ["@vegaforge/tollway-client"]
scenario-impact: none
---

# MPP channel client settler

An agent can now pay an `mpp-channel` route (#363). `createMppChannelSettler` names the channel it pays from in `TOLLWAY-CHANNEL`, answers the gate's channel challenge with a voucher signed through `@stellar/mpp/channel/client`, retries with `Authorization: Payment`, and returns the signed receipt the gate puts in `TOLLWAY-RECEIPT`. It never builds a receipt of its own.

Before anything is signed, the challenge must name the chosen channel, the offered amount and the client's network, and `@stellar/mpp` is pinned to that one channel. The receipt must be a channel commitment on that channel for the offered amount, payee and network. A refused voucher is `payment-failed` with the channel's reason, and a channel the service calls closed, settling or closing is `channel-not-open` and is not chosen again.

Which channel to pay from belongs to a `ChannelProvider`. `createManagedChannelProvider` adapts a channel manager from `@vegaforge/tollway-channels` (the client does not depend on that package): it reuses an open channel to the payee that has room for one more payment, and otherwise opens one with a deposit from `depositFor(offer)`, once for concurrent payments. A failed open is a `ChannelOpenFailedError`, which the client already treats as safe to fall back from. A persistent `store` keeps the last signed cumulative across restarts.

`createPaidFetch` replays a request without the `TOLLWAY-CHANNEL` header, which gets no channel challenge, so this settler has no `settleExchange` and is used through `client.pay()`. An end-to-end test against the gate is tracked in a follow-up issue.
