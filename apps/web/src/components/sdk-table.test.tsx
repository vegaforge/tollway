import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { sdks } from "@/lib/sdks";
import { SdkTable } from "./sdk-table";

afterEach(() => {
  cleanup();
});

describe("SdkTable", () => {
  it("has a row per SDK with its status, package and install command", () => {
    render(<SdkTable />);

    const rows = screen.getAllByRole("row").slice(1);
    expect(rows).toHaveLength(sdks.length);

    const python = rows.find((row) => within(row).queryByRole("link", { name: "Python" }));
    expect(python).toBeDefined();
    if (!python) return;
    expect(within(python).getByText("Preview")).toBeInTheDocument();
    expect(within(python).getByText("vegaforge-tollway")).toBeInTheDocument();
    expect(within(python).getByText("uv sync")).toBeInTheDocument();
  });

  it("links every language to its quickstart", () => {
    render(<SdkTable />);

    for (const sdk of sdks) {
      expect(screen.getByRole("link", { name: sdk.label })).toHaveAttribute(
        "href",
        `/docs/sdks/${sdk.id}`,
      );
    }
  });

  it("says a planned SDK has no package, rather than leaving a blank cell", () => {
    render(<SdkTable />);

    expect(screen.getAllByText("None yet")).toHaveLength(
      sdks.filter((sdk) => sdk.packageName === null).length,
    );
  });
});
