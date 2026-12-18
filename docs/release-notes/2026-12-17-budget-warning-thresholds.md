---
date: 2026-12-17
feature: Emit budget warnings at configurable policy thresholds
scope: feat
packages: [@vegaforge/tollway-core, @vegaforge/tollway-client]
scenario-impact: none
---

# Emit budget warnings at configurable policy thresholds

Agents no longer go straight from normal spending to a `PolicyBlockedError`. A
policy can name the fractions of a budget at which it wants to hear about
spend, and the client reports each crossing once.

**What changed**

`budgets.warningThresholdsBps` takes whole basis points of each budget limit,
for example `[5000, 8000, 9500]` for 50%, 80% and 95%. A `perService` entry can
override the list for its own caps. Thresholds are compared with `bigint`
math against usage that includes committed spend and live reservations.

Policy engines expose `budgetUsage(asset, payee)`, one snapshot per ceiling
with its limit, used amount, remaining room, period id and thresholds. The
client turns a crossing into a `budget:warning` event carrying the rule,
asset, payee, used and limit amounts, threshold, remaining amount and period
id. The same threshold fires once per period, even when several payments
cross it concurrently; the next period re-arms it.

`connectClientToObservability(client, sink, { agentId })` forwards warnings to
an observability hub as `budget.warning` events. The sink is structural, so
the client does not depend on the observability package, and a failed
delivery is reported without rejecting a settled payment.

Closes #364.
