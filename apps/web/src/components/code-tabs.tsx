import { Tab, Tabs } from "fumadocs-ui/components/tabs";
import { Children, isValidElement, type ReactNode } from "react";
import { LANGUAGE_GROUP_ID, type LanguageId, sdkById, sdks } from "@/lib/sdks";

/**
 * Language tabs for code samples.
 *
 * ```mdx
 * <CodeTabs>
 *   <Sample lang="typescript">...a fenced block...</Sample>
 *   <Sample lang="python">...a fenced block...</Sample>
 * </CodeTabs>
 * ```
 *
 * A tab appears only for a language that has a sample, so a page never shows
 * an empty tab. Tabs are always in the order of `sdks`, whatever order the
 * samples are written in. Every group on every page shares one storage key, so
 * choosing Python once keeps Python selected on the next page and after a
 * reload. A group without a sample for the chosen language falls back to its
 * first tab. Fumadocs' `Tabs` supplies the keyboard behaviour (arrow keys move
 * between tabs) and the ARIA roles.
 *
 * This file is a server component on purpose. `Sample` is matched by identity,
 * which only works while both components are the same function, and a client
 * boundary would turn `Sample` into a reference.
 */

export function Sample(props: { lang: LanguageId; children: ReactNode }): ReactNode {
  return props.children;
}

export function CodeTabs(props: { children: ReactNode }): ReactNode {
  const samples = new Map<LanguageId, ReactNode>();
  Children.forEach(props.children, (child) => {
    if (isValidElement<{ lang: LanguageId; children: ReactNode }>(child) && child.type === Sample) {
      samples.set(child.props.lang, child.props.children);
    }
  });

  const present = sdks.filter((sdk) => samples.has(sdk.id));
  if (present.length === 0) return null;
  const labels = present.map((sdk) => sdk.label);

  return (
    <Tabs groupId={LANGUAGE_GROUP_ID} persist items={labels}>
      {present.map((sdk) => (
        <Tab key={sdk.id} value={sdkById(sdk.id).label}>
          {samples.get(sdk.id)}
        </Tab>
      ))}
    </Tabs>
  );
}
