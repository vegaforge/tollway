import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  TOLLWAY_ERROR_CODES,
  TOLLWAY_ERROR_DETAILS,
  type TollwayErrorCode,
} from "../../packages/core/src/errors.js";
import {
  GATE_ERROR_DESCRIPTIONS,
  GATE_ERRORS,
  type GateErrorCode,
} from "../../packages/server/src/gate-errors.js";

type ErrorOrigin = "core" | "server" | "client" | "channels";
type CatalogEntry = {
  code: string;
  httpStatus: number | null;
  retryable: boolean;
  origin: ErrorOrigin;
  description: string;
};
type CatalogFile = {
  schemaVersion: 1;
  generatedBy: string;
  codes: string[];
  errors: CatalogEntry[];
};

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const OUTPUT = join(ROOT, "spec", "errors.json");
const SCHEMA = join(ROOT, "spec", "errors.schema.json");
const DOCS = join(ROOT, "docs", "gate-errors.md");
const CHECK = process.argv.includes("--check");

function stable(value: unknown): string {
  return `${JSON.stringify(value, null, 2)}\n`;
}

const GATE_CODE_SET = new Set<string>(Object.keys(GATE_ERRORS));
const CORE_CODE_SET = new Set<string>(TOLLWAY_ERROR_CODES);

function isGateCode(code: string): code is GateErrorCode {
  return GATE_CODE_SET.has(code as GateErrorCode);
}

function isCoreCode(code: string): code is TollwayErrorCode {
  return CORE_CODE_SET.has(code as TollwayErrorCode);
}

export function buildErrorCatalog(): CatalogFile {
  const codes = [...TOLLWAY_ERROR_CODES];
  const allCodes: string[] = [...codes];
  for (const code of Object.keys(GATE_ERRORS)) {
    if (!allCodes.includes(code)) allCodes.push(code);
  }

  const errors = allCodes.map((code): CatalogEntry => {
    if (isGateCode(code)) {
      const spec = GATE_ERRORS[code];
      return {
        code,
        httpStatus: spec.status,
        retryable: spec.retrySamePayment,
        origin: "server",
        description: GATE_ERROR_DESCRIPTIONS[code],
      };
    }
    if (isCoreCode(code)) {
      const details = TOLLWAY_ERROR_DETAILS[code];
      return {
        code,
        httpStatus: null,
        retryable: details.retryable,
        origin: details.origin,
        description: details.description,
      };
    }
    throw new Error(`no TypeScript definition for error code ${code}`);
  });

  return {
    schemaVersion: 1,
    generatedBy: "scripts/spec/generate-errors.ts",
    codes,
    errors,
  };
}

export function errorCatalogSchema(): unknown {
  return {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    $id: "https://tollway.dev/spec/errors.schema.json",
    title: "Tollway error catalog",
    type: "object",
    additionalProperties: false,
    required: ["schemaVersion", "generatedBy", "codes", "errors"],
    properties: {
      schemaVersion: { const: 1 },
      generatedBy: { type: "string" },
      codes: { type: "array", items: { type: "string" } },
      errors: {
        type: "array",
        items: {
          type: "object",
          additionalProperties: false,
          required: ["code", "httpStatus", "retryable", "origin", "description"],
          properties: {
            code: { type: "string", minLength: 1 },
            httpStatus: { type: ["integer", "null"], minimum: 100, maximum: 599 },
            retryable: { type: "boolean" },
            origin: { enum: ["core", "server", "client", "channels"] },
            description: { type: "string", minLength: 1 },
          },
        },
      },
    },
  };
}

const BEGIN = "<!-- BEGIN GENERATED GATE ERROR TABLE -->";
const END = "<!-- END GENERATED GATE ERROR TABLE -->";

export function renderGateErrorTable(catalog: CatalogFile): string {
  const lines = [
    "| Code | Status | Retry the same payment | Headers | Meaning |",
    "| ---- | ------ | ---------------------- | ------- | ------- |",
  ];
  for (const entry of catalog.errors) {
    if (entry.origin !== "server" || entry.httpStatus === null) continue;
    const spec = GATE_ERRORS[entry.code as GateErrorCode];
    const retry = spec.retrySamePayment
      ? spec.headers.includes("retry-after")
        ? "yes, after `Retry-After`"
        : "yes"
      : "no";
    const headers = spec.headers.map((name) => `\`${name.replaceAll("-", "-")}\``).join(", ");
    lines.push(
      `| \`${entry.code}\` | ${entry.httpStatus} | ${retry} | ${headers} | ${entry.description} |`,
    );
  }
  return `${BEGIN}\n${lines.join("\n")}\n${END}`;
}

export function renderGateErrorsDoc(catalog: CatalogFile): string {
  const current = readFileSync(DOCS, "utf8");
  const start = current.indexOf(BEGIN);
  const end = current.indexOf(END);
  if (start < 0 || end < 0 || end < start) {
    throw new Error("docs/gate-errors.md is missing the generated table markers");
  }
  return `${current.slice(0, start)}${renderGateErrorTable(catalog)}${current.slice(end + END.length)}`;
}

function main(): void {
  const catalog = buildErrorCatalog();
  const outputs = new Map<string, string>([
    [OUTPUT, stable(catalog)],
    [SCHEMA, stable(errorCatalogSchema())],
    [DOCS, renderGateErrorsDoc(catalog)],
  ]);
  if (CHECK) {
    for (const [path, output] of outputs) {
      const checkedIn = readFileSync(path, "utf8");
      if (
        path === DOCS
          ? checkedIn !== output
          : JSON.stringify(JSON.parse(checkedIn)) !== JSON.stringify(JSON.parse(output))
      ) {
        throw new Error(
          `${path} is out of date; run: pnpm --filter @vegaforge/tollway-demo exec tsx ../../scripts/spec/generate-errors.ts`,
        );
      }
    }
    return;
  }
  for (const [path, output] of outputs) {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, output);
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
