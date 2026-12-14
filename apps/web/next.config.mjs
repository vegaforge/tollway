import { fileURLToPath } from "node:url";
import { createMDX } from "fumadocs-mdx/next";

// Resolve both paths from this file, not from the working directory. Next runs
// this config from apps/web, but knip loads it from the repository root, where
// the relative defaults point at files that do not exist.
const withMDX = createMDX({
  configPath: fileURLToPath(new URL("./source.config.ts", import.meta.url)),
  outDir: fileURLToPath(new URL("./.source", import.meta.url)),
});

/** @type {import('next').NextConfig} */
const config = {
  reactStrictMode: true,
};

export default withMDX(config);
