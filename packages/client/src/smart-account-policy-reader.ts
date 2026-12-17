import type {
  InstalledSpendingLimit,
  SmartAccountPolicyReader,
} from "@vegaforge/tollway-core"; // export these from core index if not already

export type SorobanRpcLike = {
  /** Simulate a contract call; must not submit. Shape can match stellar-sdk rpc.Server */
  simulateTransaction(tx: unknown): Promise<unknown>;
};

export type SmartAccountPolicyReaderOptions = {
  rpc: SorobanRpcLike;
  /** Smart account contract id (C...) */
  accountContractId: string;
  /** asset → token contract id */
  tokenContracts: Readonly<Record<string, string>>;
  /**
   * Build the unsigned simulation tx / host invocation for reading
   * spending-limit state for one token. Repo-specific; plug OZ policy entrypoints.
   */
  buildReadTx: (args: {
    accountContractId: string;
    tokenContract: string;
  }) => unknown;
  /** Parse simulation result → limit + periodLedgers */
  parseSimulation: (sim: unknown, asset: string, tokenContract: string) => InstalledSpendingLimit | null;
};

export function createSorobanSmartAccountPolicyReader(
  options: SmartAccountPolicyReaderOptions,
): SmartAccountPolicyReader {
  return {
    async readSpendingLimits() {
      const out: InstalledSpendingLimit[] = [];
      for (const [asset, tokenContract] of Object.entries(options.tokenContracts)) {
        const tx = options.buildReadTx({
          accountContractId: options.accountContractId,
          tokenContract,
        });
        const sim = await options.rpc.simulateTransaction(tx);
        const parsed = options.parseSimulation(sim, asset, tokenContract);
        if (parsed) out.push(parsed);
      }
      return out;
    },
  };
}
