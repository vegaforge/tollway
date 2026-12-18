import { defineConfig } from "tsup";

export default defineConfig({
  entry: ["src/index.ts"],
  format: ["esm"],
  target: "node22",
  bundle: true,
  noExternal: ["zod"],
  sourcemap: false,
  clean: true,
});
