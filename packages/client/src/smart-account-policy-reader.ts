/**
 * Reads the spending limits installed on an OpenZeppelin Stellar smart
 * account, for `checkSmartAccountPolicy` (#295).
 *
 * Every read is a Soroban RPC simulation. Nothing is signed or submitted.
 * The contract interface is the one in OpenZeppelin stellar-contracts v0.8.0:
 * `get_context_rule(id)` on the account, and
 * `get_spending_limit_data(rule_id, account)` on the policy contract.
 */

import {
  Account,
  Address,
  BASE_FEE,
  Contract,
  Networks,
  nativeToScVal,
  rpc,
  scValToNative,
  TransactionBuilder,
  type xdr,
} from "@stellar/stellar-sdk";
import {
  type InstalledSpendingLimit,
  type SmartAccountPolicyReader,
  type StellarNetwork,
  TollwayError,
} from "@vegaforge/tollway-core";
import { z } from "zod";

/** The one RPC method the reader needs. A stellar-sdk `rpc.Server` fits. */
export type SmartAccountPolicyRpc = Pick<rpc.Server, "simulateTransaction">;

/** Where one asset's limit is installed. */
export type SmartAccountPolicyTarget = {
  /** The asset's token contract (`C...`). */
  tokenContract: string;
  /**
   * The context rule the agent signs under. The account has no call that
   * lists rule ids, so the caller names the rule.
   */
  contextRuleId: number;
};

export type SorobanSmartAccountPolicyReaderOptions = {
  rpc: SmartAccountPolicyRpc;
  network: StellarNetwork;
  /** The smart account (`C...`). */
  accountContract: string;
  /** The deployed spending-limit policy contract (`C...`). */
  policyContract: string;
  /** Asset name, as used in the plan, to where its limit is installed. */
  targets: Readonly<Record<string, SmartAccountPolicyTarget>>;
};

// A simulation needs a source account but never charges or authorises it, so
// the all-zero account does. It does not have to exist on the network.
const SIMULATION_SOURCE = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";

// Contract errors that mean "nothing is installed here" rather than a failure.
const CONTEXT_RULE_NOT_FOUND = 3000;
const SPENDING_LIMIT_NOT_INSTALLED = 3220;

const contextRuleSchema = z.object({
  context_type: z.array(z.unknown()).min(1),
  policies: z.array(z.string()),
  valid_until: z.number().int().nullish(),
});

const spendingLimitSchema = z.object({
  spending_limit: z.bigint().positive(),
  period_ledgers: z.number().int().positive(),
});

type Simulated = { value: unknown; latestLedger: number };

/**
 * Creates a reader that checks, for each asset, that the named context rule
 * is live, is scoped to that token and carries the spending-limit policy, and
 * then returns the installed limit. An asset that fails any of those checks is
 * left out, which the checker reports as `missing`.
 *
 * It covers the named rules only. Another rule on the same account, such as a
 * default rule held by the owner, can still allow transfers without a limit.
 */
export function createSorobanSmartAccountPolicyReader(
  options: SorobanSmartAccountPolicyReaderOptions,
): SmartAccountPolicyReader {
  const { accountContract, policyContract } = options;
  const account = new Contract(accountContract);
  const policy = new Contract(policyContract);

  async function simulate(
    operation: xdr.Operation,
    notFoundCode: number,
  ): Promise<Simulated | undefined> {
    const transaction = new TransactionBuilder(new Account(SIMULATION_SOURCE, "0"), {
      fee: BASE_FEE,
      networkPassphrase: options.network === "mainnet" ? Networks.PUBLIC : Networks.TESTNET,
    })
      .addOperation(operation)
      .setTimeout(0)
      .build();
    const response = await options.rpc.simulateTransaction(transaction);
    if (rpc.Api.isSimulationError(response)) {
      if (response.error.includes(`Error(Contract, #${notFoundCode})`)) return undefined;
      throw new TollwayError(
        "invalid-policy",
        `could not read the smart-account policy: ${response.error}`,
      );
    }
    if (!response.result) {
      throw new TollwayError("invalid-policy", "the smart-account simulation returned no result");
    }
    return { value: scValToNative(response.result.retval), latestLedger: response.latestLedger };
  }

  async function readLimit(
    asset: string,
    { tokenContract, contextRuleId }: SmartAccountPolicyTarget,
  ): Promise<InstalledSpendingLimit | undefined> {
    const ruleId = nativeToScVal(contextRuleId, { type: "u32" });

    const ruleResult = await simulate(
      account.call("get_context_rule", ruleId),
      CONTEXT_RULE_NOT_FOUND,
    );
    if (!ruleResult) return undefined;
    const rule = parse(contextRuleSchema, ruleResult.value, "context rule");
    const [kind, scope] = rule.context_type;
    const scopedToToken = kind === "CallContract" && scope === tokenContract;
    // The account accepts a rule up to and including its `valid_until` ledger.
    const expired = rule.valid_until != null && rule.valid_until < ruleResult.latestLedger;
    if (!scopedToToken || expired || !rule.policies.includes(policyContract)) return undefined;

    const limitResult = await simulate(
      policy.call("get_spending_limit_data", ruleId, new Address(accountContract).toScVal()),
      SPENDING_LIMIT_NOT_INSTALLED,
    );
    if (!limitResult) return undefined;
    const data = parse(spendingLimitSchema, limitResult.value, "spending limit");
    return {
      asset,
      tokenContract,
      limit: data.spending_limit.toString(),
      periodLedgers: data.period_ledgers,
    };
  }

  return {
    async readSpendingLimits() {
      const limits = await Promise.all(
        Object.entries(options.targets).map(([asset, target]) => readLimit(asset, target)),
      );
      return limits.filter((limit) => limit !== undefined);
    },
  };
}

function parse<T>(schema: z.ZodType<T>, value: unknown, what: string): T {
  const parsed = schema.safeParse(value);
  if (!parsed.success) {
    throw new TollwayError(
      "invalid-policy",
      `the smart account returned an unexpected ${what}: ${z.prettifyError(parsed.error)}`,
    );
  }
  return parsed.data;
}
