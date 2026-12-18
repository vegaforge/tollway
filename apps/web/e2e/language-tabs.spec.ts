import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";

// Pages that carry language tabs. The first is the SDK index, the second a
// concept page, so a choice made on one must show up on the other.
const INDEX = "/docs/sdks";
const RECEIPTS = "/docs/receipts";

function tab(page: Page, name: string) {
  return page.getByRole("tab", { name, exact: true }).first();
}

async function seriousViolations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  return results.violations
    .filter((violation) => violation.impact === "serious" || violation.impact === "critical")
    .map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      targets: violation.nodes.map((node) => node.target.join(" ")),
    }));
}

test("shows a tab only for languages that have a sample", async ({ page }) => {
  await page.goto(INDEX);

  await expect(tab(page, "TypeScript")).toBeVisible();
  await expect(tab(page, "Python")).toBeVisible();
  await expect(page.getByRole("tab", { name: "Rust", exact: true })).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "Go", exact: true })).toHaveCount(0);
});

test("the chosen language persists across pages and reloads", async ({ page }) => {
  await page.goto(INDEX);
  await expect(tab(page, "TypeScript")).toHaveAttribute("aria-selected", "true");

  await tab(page, "Python").click();
  await expect(tab(page, "Python")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("from tollway import hash_offer").first()).toBeVisible();

  await page.reload();
  await expect(tab(page, "Python")).toHaveAttribute("aria-selected", "true");

  await page.goto(RECEIPTS);
  await expect(tab(page, "Python")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("from tollway import hash_offer").first()).toBeVisible();

  // Going back to TypeScript is remembered the same way.
  await tab(page, "TypeScript").click();
  await page.goto(INDEX);
  await expect(tab(page, "TypeScript")).toHaveAttribute("aria-selected", "true");
});

test("the tabs work from the keyboard", async ({ page }) => {
  await page.goto(INDEX);

  await tab(page, "TypeScript").focus();
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, "Python")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(tab(page, "Python")).toHaveAttribute("aria-selected", "true");

  await page.keyboard.press("ArrowLeft");
  await expect(tab(page, "TypeScript")).toBeFocused();
});

for (const route of [INDEX, "/docs/sdks/python", "/docs/sdks/rust", RECEIPTS]) {
  test(`${route} has no serious accessibility violations`, async ({ page }) => {
    await page.goto(route);
    await expect(page.locator("main, article").first()).toBeVisible();

    expect(await seriousViolations(page)).toEqual([]);
  });
}
