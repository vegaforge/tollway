import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { CodeTabs, Sample } from "./code-tabs";

beforeEach(() => {
  window.localStorage.clear();
  window.sessionStorage.clear();
});

afterEach(() => {
  cleanup();
});

function tabs(): string[] {
  return screen.getAllByRole("tab").map((tab) => tab.textContent ?? "");
}

describe("CodeTabs", () => {
  it("shows one tab per language that has a sample, in the SDK order", () => {
    render(
      <CodeTabs>
        <Sample lang="python">
          <pre>python sample</pre>
        </Sample>
        <Sample lang="typescript">
          <pre>typescript sample</pre>
        </Sample>
      </CodeTabs>,
    );

    expect(tabs()).toEqual(["TypeScript", "Python"]);
  });

  it("hides languages that have no sample instead of showing empty tabs", () => {
    render(
      <CodeTabs>
        <Sample lang="rust">
          <pre>rust sample</pre>
        </Sample>
      </CodeTabs>,
    );

    expect(tabs()).toEqual(["Rust"]);
    expect(screen.queryByRole("tab", { name: "Go" })).toBeNull();
    expect(screen.queryByRole("tab", { name: "Python" })).toBeNull();
  });

  it("renders nothing when no language has a sample", () => {
    const { container } = render(<CodeTabs>{null}</CodeTabs>);

    expect(container).toBeEmptyDOMElement();
  });

  it("ignores children that are not samples", () => {
    render(
      <CodeTabs>
        <p>stray text</p>
        <Sample lang="go">
          <pre>go sample</pre>
        </Sample>
      </CodeTabs>,
    );

    expect(tabs()).toEqual(["Go"]);
    expect(screen.queryByText("stray text")).toBeNull();
  });

  it("shows the sample of the selected tab", () => {
    render(
      <CodeTabs>
        <Sample lang="typescript">
          <pre>typescript sample</pre>
        </Sample>
        <Sample lang="python">
          <pre>python sample</pre>
        </Sample>
      </CodeTabs>,
    );

    expect(screen.getByText("typescript sample")).toBeVisible();
    fireEvent.mouseDown(screen.getByRole("tab", { name: "Python" }));
    fireEvent.click(screen.getByRole("tab", { name: "Python" }));
    expect(screen.getByRole("tab", { name: "Python" })).toHaveAttribute("aria-selected", "true");
  });

  it("renders an accessible tab list, with arrow-key behaviour left to Fumadocs", () => {
    render(
      <CodeTabs>
        <Sample lang="typescript">
          <pre>typescript sample</pre>
        </Sample>
        <Sample lang="python">
          <pre>python sample</pre>
        </Sample>
      </CodeTabs>,
    );

    expect(screen.getByRole("tablist")).toBeInTheDocument();
    expect(screen.getAllByRole("tab")).toHaveLength(2);
    expect(screen.getAllByRole("tabpanel").length).toBeGreaterThan(0);
  });
});
