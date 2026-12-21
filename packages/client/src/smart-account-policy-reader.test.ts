import { Address, nativeToScVal, rpc, scValToNative, xdr } from "@stellar/stellar-sdk";
import { checkSmartAccountPolicy, planSmartAccountPolicy } from "@vegaforge/tollway-core";
import { describe, expect, it } from "vitest";
import {
  createSorobanSmartAccountPolicyReader,
  type SmartAccountPolicyRpc,
} from "./smart-account-policy-reader.js";

const contract = (byte: number) => Address.contract(Buffer.alloc(32, byte)).toString();
const ACCOUNT = contract(1);
const POLICY = contract(2);
const TOKEN = contract(3);
const OTHER = contract(4);
const LEDGER = 1_000;

// The responses below are encoded from the struct definitions in
// OpenZeppelin stellar-contracts v0.8.0, then parsed by the SDK as it parses
// a real RPC reply. Soroban encodes a struct as a map with symbol keys.
const struct = (fields: Record<string, xdr.ScVal>) =>
  xdr.ScVal.scvMap(
    Object.keys(fields)
      .sort()
      .map(
        (key) =>
          new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol(key), val: fields[key] as xdr.ScVal }),
      ),
  );
const u32 = (value: number) => nativeToScVal(value, { type: "u32" });
const i128 = (value: bigint) => nativeToScVal(value, { type: "i128" });
const address = (value: string) => new Address(value).toScVal();

function ruleXdr(rule: { scope?: string; policies?: string[]; validUntil?: number } = {}) {
  return struct({
    id: u32(1),
    context_type: xdr.ScVal.scvVec([
      xdr.ScVal.scvSymbol("CallContract"),
      address(rule.scope ?? TOKEN),
    ]),
    name: nativeToScVal("agent"),
    signers: xdr.ScVal.scvVec([]),
    signer_ids: xdr.ScVal.scvVec([]),
    policies: xdr.ScVal.scvVec((rule.policies ?? [POLICY]).map(address)),
    policy_ids: xdr.ScVal.scvVec([u32(0)]),
    valid_until: rule.validUntil === undefined ? xdr.ScVal.scvVoid() : u32(rule.validUntil),
  });
}

const limitXdr = (limit: bigint, period: number) =>
  struct({
    spending_limit: i128(limit),
    period_ledgers: u32(period),
    spending_history: xdr.ScVal.scvVec([]),
    cached_total_spent: i128(0n),
  });

const success = (retval: xdr.ScVal) =>
  rpc.parseRawSimulation({
    id: "1",
    latestLedger: LEDGER,
    minResourceFee: "100",
    transactionData: new xdr.SorobanTransactionData({
      ext: xdr.SorobanTransactionDataExt.v0(),
      resources: new xdr.SorobanResources({
        footprint: new xdr.LedgerFootprint({ readOnly: [], readWrite: [] }),
        instructions: 0,
        diskReadBytes: 0,
        writeBytes: 0,
      }),
      resourceFee: 0n,
    }).toXdr("base64"),
    results: [{ auth: [], xdr: retval.toXdr("base64") }],
  });
const failure = (error: string) => rpc.parseRawSimulation({ id: "1", latestLedger: LEDGER, error });

type Reply = ReturnType<typeof success>;

function setup(replies: { rule: Reply; limit?: Reply }) {
  const calls: { contract: string; method: string; args: unknown[] }[] = [];
  const server: SmartAccountPolicyRpc = {
    simulateTransaction: async (transaction) => {
      const operation = transaction.operations[0];
      if (operation?.type !== "invokeHostFunction") throw new Error("not a contract call");
      if (operation.func.type !== "hostFunctionTypeInvokeContract") {
        throw new Error("not a contract invocation");
      }
      const invocation = operation.func.invokeContract;
      const method = invocation.functionName.toString();
      calls.push({
        contract: Address.fromScAddress(invocation.contractAddress).toString(),
        method,
        args: invocation.args.map((arg) => scValToNative(arg)),
      });
      const reply = method === "get_context_rule" ? replies.rule : replies.limit;
      if (!reply) throw new Error(`unexpected call to ${method}`);
      return reply;
    },
  };
  const reader = createSorobanSmartAccountPolicyReader({
    rpc: server,
    network: "testnet",
    accountContract: ACCOUNT,
    policyContract: POLICY,
    targets: { USDC: { tokenContract: TOKEN, contextRuleId: 1 } },
  });
  return { reader, calls };
}

describe("createSorobanSmartAccountPolicyReader", () => {
  it.each([
    ["weaker", 101n, 10],
    ["equal", 100n, 10],
    ["stronger", 99n, 10],
    // A rolling limit that refills sooner lets more through.
    ["weaker", 100n, 9],
    ["stronger", 100n, 11],
  ])("reports %s for a limit of %s over %s ledgers", async (status, limit, period) => {
    const { reader } = setup({
      rule: success(ruleXdr()),
      limit: success(limitXdr(limit, period)),
    });
    const plan = planSmartAccountPolicy(
      { policyVersion: 1, budgets: { daily: "100" } },
      { tokenContracts: { USDC: TOKEN }, dailyPeriodLedgers: 10 },
    );
    const result = await checkSmartAccountPolicy(plan, reader);
    expect(result).toEqual([expect.objectContaining({ asset: "USDC", status })]);
  });

  it("asks the account for the rule and the policy contract for the limit", async () => {
    const { reader, calls } = setup({
      rule: success(ruleXdr({ validUntil: LEDGER })),
      limit: success(limitXdr(100n, 10)),
    });
    expect(await reader.readSpendingLimits()).toEqual([
      { asset: "USDC", tokenContract: TOKEN, limit: "100", periodLedgers: 10 },
    ]);
    expect(calls).toEqual([
      { contract: ACCOUNT, method: "get_context_rule", args: [1] },
      { contract: POLICY, method: "get_spending_limit_data", args: [1, ACCOUNT] },
    ]);
  });

  it.each([
    ["is scoped to another token", { scope: OTHER }],
    ["does not carry the policy", { policies: [OTHER] }],
    ["has expired", { validUntil: LEDGER - 1 }],
  ])("reports no limit when the rule %s", async (_name, rule) => {
    const { reader } = setup({ rule: success(ruleXdr(rule)) });
    expect(await reader.readSpendingLimits()).toEqual([]);
  });

  it("reports no limit when the rule or the limit does not exist", async () => {
    const noRule = setup({ rule: failure("HostError: Error(Contract, #3000)") });
    expect(await noRule.reader.readSpendingLimits()).toEqual([]);
    const noLimit = setup({
      rule: success(ruleXdr()),
      limit: failure("HostError: Error(Contract, #3220)"),
    });
    expect(await noLimit.reader.readSpendingLimits()).toEqual([]);
  });

  it("throws on any other simulation error or an unexpected reply", async () => {
    const failed = setup({ rule: failure("HostError: Error(Budget, ExceededLimit)") });
    await expect(failed.reader.readSpendingLimits()).rejects.toMatchObject({
      code: "invalid-policy",
    });
    const malformed = setup({
      rule: success(ruleXdr()),
      limit: success(struct({ spending_limit: u32(100) })),
    });
    await expect(malformed.reader.readSpendingLimits()).rejects.toThrow(
      "unexpected spending limit",
    );
  });
});
