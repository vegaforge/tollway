import { rpc } from "@stellar/stellar-sdk";
import { checkSmartAccountPolicy, planSmartAccountPolicy } from "@vegaforge/tollway-core";
import { describe, expect, it } from "vitest";
import { createSorobanSmartAccountPolicyReader } from "./smart-account-policy-reader.js";

/**
 * Opt-in integration test: reads a spending limit from a real OpenZeppelin
 * smart account on Stellar testnet. It only simulates, so it needs no key and
 * no funds. Deploy the account and spending-limit policy from
 * OpenZeppelin/stellar-contracts v0.8.0 (examples/multisig-smart-account),
 * install a limit on a rule scoped to the token, then run:
 *
 *   TOLLWAY_SMART_ACCOUNT_TESTNET=true \
 *   TOLLWAY_SMART_ACCOUNT=C... \
 *   TOLLWAY_SMART_ACCOUNT_POLICY=C... \
 *   TOLLWAY_SMART_ACCOUNT_TOKEN=C... \
 *   TOLLWAY_SMART_ACCOUNT_RULE_ID=1 \
 *   TOLLWAY_SMART_ACCOUNT_LIMIT=10000000 \
 *   TOLLWAY_SMART_ACCOUNT_PERIOD_LEDGERS=17280 \
 *   pnpm --filter @vegaforge/tollway-client test smart-account-policy-reader.integration
 */
const RUN = process.env.TOLLWAY_SMART_ACCOUNT_TESTNET === "true";
const env = (name: string) => process.env[`TOLLWAY_SMART_ACCOUNT${name}`] ?? "";

describe.skipIf(!RUN)("createSorobanSmartAccountPolicyReader (testnet integration)", () => {
  it("finds the installed limit equal to the plan", async () => {
    const tokenContract = env("_TOKEN");
    const plan = planSmartAccountPolicy(
      { policyVersion: 1, budgets: { daily: env("_LIMIT") } },
      {
        tokenContracts: { TOKEN: tokenContract },
        dailyPeriodLedgers: Number(env("_PERIOD_LEDGERS")),
      },
    );
    const reader = createSorobanSmartAccountPolicyReader({
      rpc: new rpc.Server("https://soroban-testnet.stellar.org"),
      network: "testnet",
      accountContract: env(""),
      policyContract: env("_POLICY"),
      targets: { TOKEN: { tokenContract, contextRuleId: Number(env("_RULE_ID")) } },
    });
    const result = await checkSmartAccountPolicy(plan, reader);
    expect(result).toEqual([expect.objectContaining({ asset: "TOKEN", status: "equal" })]);
  }, 60_000);
});
