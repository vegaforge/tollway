import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";
import { CodeTabs, Sample } from "@/components/code-tabs";
import { PaymentPlayground } from "@/components/payment-playground-loader";
import { SdkTable } from "@/components/sdk-table";

/**
 * The MDX component map for the docs corpus. Every MDX file picks these up
 * without an explicit import. Add shared components (callouts, tabs, cards)
 * here as the docs grow.
 */
export function getMDXComponents(components?: MDXComponents): MDXComponents {
  return {
    ...defaultMdxComponents,
    CodeTabs,
    PaymentPlayground,
    Sample,
    SdkTable,
    ...components,
  };
}
