import { configFromEnv, createMockServer, listen } from "./service.js";

const config = configFromEnv(process.env);
const host = process.env.MOCK_FACILITATOR_HOST ?? "127.0.0.1";
const port = Number(process.env.MOCK_FACILITATOR_PORT ?? "8080");
if (!Number.isInteger(port) || port < 0 || port > 65535) {
  throw new Error("MOCK_FACILITATOR_PORT must be a TCP port from 0 to 65535");
}

const { server } = createMockServer(config);
const running = await listen(server, host, port);
process.stdout.write(
  `mock facilitator listening on ${running.address} (network ${config.network}, fault ${config.fault})\n`,
);

let closing = false;
async function shutdown(): Promise<void> {
  if (closing) {
    return;
  }
  closing = true;
  await running.close();
}
process.on("SIGINT", () => void shutdown());
process.on("SIGTERM", () => void shutdown());
