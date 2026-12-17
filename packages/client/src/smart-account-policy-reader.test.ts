import { planSmartAccountPolicy, checkSmartAccountPolicy } from "@vegaforge/tollway-core";
import { createSorobanSmartAccountPolicyReader } from "./smart-account-policy-reader.js";
import weaker from "./__fixtures__/smart-account-policy/weaker.json";
// ... equal, stronger

it("checker: weaker / equal / stronger from fixtures", async () => {
  const plan = planSmartAccountPolicy(
    { policyVersion: 1, budgets: { daily: "100" } },
    { tokenContracts: { A: "CA", B: "CB", C: "CC" }, dailyPeriodLedgers: 10 },
  );
  const responses = [weaker, equal, stronger]; // one sim per asset order
  let i = 0;
  const reader = createSorobanSmartAccountPolicyReader({
    rpc: { simulateTransaction: async () => responses[i++] },
    accountContractId: "CACCOUNT",
    tokenContracts: { A: "CA", B: "CB", C: "CC" },
    buildReadTx: () => ({}),
    parseSimulation: (sim, asset, tokenContract) =>
      /* map fixture → InstalledSpendingLimit */ null as never,
  });
  const result = await checkSmartAccountPolicy(plan, reader);
  expect(result.map((e) => e.status)).toEqual(["weaker", "equal", "stronger"]);
});
