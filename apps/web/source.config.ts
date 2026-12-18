import { defineConfig, defineDocs, frontmatterSchema, metaSchema } from "fumadocs-mdx/config";

export const docs = defineDocs({
  dir: "src/content/docs",
  docs: { schema: frontmatterSchema },
  meta: { schema: metaSchema },
});

export default defineConfig({
  mdxOptions: {
    // The default GitHub themes color keywords and parameter names at 3 to 4:1
    // on the code background, below the 4.5:1 that WCAG AA asks for, so every
    // code block on the site failed the axe contrast check. The high-contrast
    // variants of the same themes pass.
    rehypeCodeOptions: {
      themes: { light: "github-light-high-contrast", dark: "github-dark-high-contrast" },
    },
  },
});
