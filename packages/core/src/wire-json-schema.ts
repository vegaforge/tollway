import { z } from "zod";

/** Converts one of the zod schemas that validates a wire shape into JSON Schema. */
export function wireJsonSchema(
  schema: z.ZodType,
  metadata: { id: string; title: string; description: string },
): Record<string, unknown> {
  const { $schema: _dialect, ...body } = z.toJSONSchema(schema, {
    target: "draft-2020-12",
    io: "output",
    unrepresentable: "any",
  });
  return {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    $id: metadata.id,
    title: metadata.title,
    description: metadata.description,
    ...body,
  };
}
