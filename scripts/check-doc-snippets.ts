/**
 * Doc snippet checker (#372).
 *
 * Extracts every ```ts / ```typescript code block from the README and every
 * .mdx file under apps/web/src/content/docs, writes each to a temporary
 * .ts file, and type-checks them with the TypeScript compiler API (no
 * child_process). Runnable blocks are identified by a leading
 * // @run comment and executed with `node --input-type=module`.
 *
 * Usage:
 *   node --experimental-strip-types scripts/check-doc-snippets.ts
 *   node --experimental-strip-types scripts/check-doc-snippets.ts --check
 *
 * --check exits with a non-zero code when any snippet fails to type-check or
 * throws at runtime. This is the CI mode; without --check the script prints
 * results but always exits 0 (useful for local exploration).
 *
 * To mark a snippet as not runnable: add a line
 *   // @no-run
 * anywhere in the block. All blocks are type-checked regardless.
 *
 * Snippets that import package-local modules (e.g. @vegaforge/tollway-core)
 * are type-checked against the built .d.ts files in dist/. Run `pnpm build`
 * before this script if the dist is stale.
 */

import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const CHECK_MODE = process.argv.includes("--check");

// ---------------------------------------------------------------------------
// 1. Collect source files.
// ---------------------------------------------------------------------------

function collectDocFiles(): string[] {
  const files: string[] = [join(ROOT, "README.md")];
  const docsDir = join(ROOT, "apps", "web", "src", "content", "docs");
  function walk(dir: string): void {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name.endsWith(".mdx")) files.push(full);
    }
  }
  try {
    walk(docsDir);
  } catch {
    // docs directory may not exist in all checkouts; README is enough for CI.
  }
  return files;
}

// ---------------------------------------------------------------------------
// 2. Extract TypeScript blocks.
// ---------------------------------------------------------------------------

type Snippet = {
  /** Source file this came from. */
  file: string;
  /** 1-based line number of the opening fence in the source. */
  line: number;
  /** The raw text between the fences. */
  code: string;
  /** Whether the block carries a @run comment. */
  runnable: boolean;
  /** Whether the block is explicitly marked @no-run. */
  noRun: boolean;
};

const TS_FENCE = /^```(?:ts|typescript)(?:\s+.*)?$/;
const CLOSE_FENCE = /^```\s*$/;

function extractSnippets(file: string): Snippet[] {
  const lines = readFileSync(file, "utf-8").split("\n");
  const snippets: Snippet[] = [];
  let inside = false;
  let startLine = 0;
  const buffer: string[] = [];

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    if (!inside) {
      if (TS_FENCE.test(line.trim())) {
        inside = true;
        startLine = i + 1; // 1-based
        buffer.length = 0;
      }
    } else {
      if (CLOSE_FENCE.test(line.trim())) {
        inside = false;
        const code = buffer.join("\n");
        const noRun = code.includes("// @no-run");
        const runnable = !noRun && code.includes("// @run");
        snippets.push({ file, line: startLine, code, runnable, noRun });
      } else {
        buffer.push(line);
      }
    }
  }
  return snippets;
}

// ---------------------------------------------------------------------------
// 3. Type-check a snippet.
// ---------------------------------------------------------------------------

function typeCheckSnippet(
  snippet: Snippet,
  workDir: string,
  tsconfigPaths: ts.CompilerOptions,
): ts.Diagnostic[] {
  const hash = createHash("sha1")
    .update(snippet.file + ":" + snippet.line)
    .digest("hex")
    .slice(0, 8);
  const tmpFile = join(workDir, `snippet-${hash}.ts`);
  // Wrap the snippet in a module-level scope so ambient declarations don't
  // bleed across snippets.
  writeFileSync(
    tmpFile,
    `// @ts-check\n// Source: ${snippet.file}:${snippet.line}\n${snippet.code}\nexport {};\n`,
  );

  const program = ts.createProgram([tmpFile], {
    ...tsconfigPaths,
    noEmit: true,
    // Snippets are loose scripts; we do not want strict top-level checks.
    isolatedModules: false,
    skipLibCheck: true,
  });
  const diagnostics = ts.getPreEmitDiagnostics(program, program.getSourceFile(tmpFile));
  return [...diagnostics];
}

// ---------------------------------------------------------------------------
// 4. Run a snippet.
// ---------------------------------------------------------------------------

async function runSnippet(snippet: Snippet): Promise<{ ok: true } | { ok: false; error: Error }> {
  // Run the snippet as an ESM module via dynamic import of a temp file.
  const hash = createHash("sha1")
    .update("run:" + snippet.file + ":" + snippet.line)
    .digest("hex")
    .slice(0, 8);
  const tmpFile = join(tmpdir(), `tollway-snippet-run-${hash}.mjs`);
  try {
    writeFileSync(tmpFile, snippet.code);
    await import(tmpFile);
    return { ok: true };
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err : new Error(String(err)) };
  } finally {
    try {
      rmSync(tmpFile);
    } catch {
      // best-effort cleanup
    }
  }
}

// ---------------------------------------------------------------------------
// 5. Main.
// ---------------------------------------------------------------------------

type SnippetResult = {
  snippet: Snippet;
  diagnostics: ts.Diagnostic[];
  runError?: Error;
};

async function main(): Promise<void> {
  const workDir = join(tmpdir(), `tollway-snippets-${Date.now()}`);
  mkdirSync(workDir, { recursive: true });

  try {
    // Load the base tsconfig compiler options so snippets are checked with
    // the project's strictness settings.
    const configPath = join(ROOT, "tsconfig.base.json");
    const configFile = ts.readConfigFile(configPath, ts.sys.readFile);
    const { options: tsconfigOptions } = ts.parseJsonConfigFileContent(
      configFile.config,
      ts.sys,
      ROOT,
    );

    const files = collectDocFiles();
    const allSnippets: Snippet[] = files.flatMap(extractSnippets);

    console.log(
      `Checking ${allSnippets.length} TypeScript snippets from ${files.length} source file(s)…`,
    );

    const results: SnippetResult[] = [];

    for (const snippet of allSnippets) {
      const diagnostics = typeCheckSnippet(snippet, workDir, tsconfigOptions);
      let runError: Error | undefined;

      if (snippet.runnable) {
        const outcome = await runSnippet(snippet);
        if (!outcome.ok) runError = outcome.error;
      }

      results.push({ snippet, diagnostics, runError });
    }

    // ---------------------------------------------------------------------------
    // Report.
    // ---------------------------------------------------------------------------

    let failures = 0;
    const formatHost: ts.FormatDiagnosticsHost = {
      getCurrentDirectory: () => ROOT,
      getCanonicalFileName: (f) => f,
      getNewLine: () => "\n",
    };

    for (const { snippet, diagnostics, runError } of results) {
      const relFile = snippet.file.replace(ROOT + "/", "");
      if (diagnostics.length > 0) {
        failures += 1;
        console.error(
          `\n❌ Type error in ${relFile}:${snippet.line}\n${ts.formatDiagnostics(diagnostics, formatHost)}`,
        );
      }
      if (runError) {
        failures += 1;
        console.error(
          `\n❌ Runtime error in ${relFile}:${snippet.line}\n   ${runError.message}`,
        );
      }
    }

    const passed = results.length - failures;
    console.log(`\n✔ ${passed} of ${results.length} snippet(s) passed.`);

    if (failures > 0) {
      console.error(`${failures} snippet(s) failed.`);
      if (CHECK_MODE) process.exit(1);
    }
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error("check-doc-snippets: unexpected error:", err);
  process.exit(1);
});
