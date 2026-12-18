import { defineConfig, devices } from "@playwright/test";

/**
 * Browser tests for the docs site: the language tabs and the accessibility of
 * the pages that carry them. They run against the production build (`next
 * build` happens in the `test:e2e` script, `next start` here), the same way
 * the dashboard's suite does.
 */

const port = 3105;
const baseURL = `http://127.0.0.1:${port}`;

// Lets a machine with a system Chromium skip the Playwright download.
const chromiumExecutable = process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  workers: 2,
  forbidOnly: Boolean(process.env.CI),
  // No retries: a flaky test is a bug to fix, not a result to retry past.
  retries: 0,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
    launchOptions: chromiumExecutable ? { executablePath: chromiumExecutable } : undefined,
  },
  projects: [
    { name: "light", use: { ...devices["Desktop Chrome"], colorScheme: "light" } },
    { name: "dark", use: { ...devices["Desktop Chrome"], colorScheme: "dark" } },
  ],
  webServer: {
    command: `pnpm exec next start -H 127.0.0.1 -p ${port}`,
    url: `${baseURL}/docs/sdks`,
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
});
