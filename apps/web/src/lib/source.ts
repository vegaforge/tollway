import { loader } from "fumadocs-core/source";
import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";

/**
 * The MDX corpus: its collection, then the single entry point everything that
 * reads it uses (the page tree, slug lookup and static params). Fumadocs MDX
 * compiles the content (wired by withMDX in next.config).
 */
export const docs = defineDocs({
  dir: "src/content/docs",
  docs: { schema: pageSchema },
  meta: { schema: metaSchema },
});

export const source = loader(docs.toFumadocsSource(), { baseUrl: "/docs" });
