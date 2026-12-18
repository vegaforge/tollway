/**
 * The SDKs the docs describe, in the order readers see them. One place holds
 * the language list, its status, and how to install it, so the language tabs,
 * the SDK table and the quickstart pages cannot disagree.
 */

/** Where an SDK stands: not started, usable but unstable, or settled. */
export type SdkStatus = "planned" | "preview" | "stable";

export type LanguageId = "typescript" | "python" | "rust" | "go" | "jvm" | "dotnet";

export type Sdk = {
  id: LanguageId;
  /** The tab and page label. */
  label: string;
  status: SdkStatus;
  /** The package a reader depends on, or null while there is none. */
  packageName: string | null;
  /** The command that installs it, or null while there is none. */
  install: string | null;
  /** Shown instead of an install command when there is none, or to qualify one. */
  installNote?: string;
  /** The fenced-code language tag used for this SDK's samples. */
  fence: string;
};

export const sdks: readonly Sdk[] = [
  {
    id: "typescript",
    label: "TypeScript",
    status: "preview",
    packageName: "@vegaforge/tollway-client",
    install: "pnpm add @vegaforge/tollway-client",
    fence: "ts",
  },
  {
    id: "python",
    label: "Python",
    status: "preview",
    packageName: "vegaforge-tollway",
    install: "uv sync",
    installNote: "Run it in sdks/python of the repository. It is not on PyPI yet.",
    fence: "python",
  },
  {
    id: "rust",
    label: "Rust",
    status: "planned",
    packageName: null,
    install: null,
    installNote: "Not started.",
    fence: "rust",
  },
  {
    id: "go",
    label: "Go",
    status: "planned",
    packageName: null,
    install: null,
    installNote: "Not started.",
    fence: "go",
  },
  {
    id: "jvm",
    label: "Java / Kotlin",
    status: "planned",
    packageName: null,
    install: null,
    installNote: "Not started.",
    fence: "java",
  },
  {
    id: "dotnet",
    label: "C#",
    status: "planned",
    packageName: null,
    install: null,
    installNote: "Not started.",
    fence: "csharp",
  },
];

/** Every language id, in display order. */
export const languageIds: readonly LanguageId[] = sdks.map((sdk) => sdk.id);

export function sdkById(id: LanguageId): Sdk {
  const found = sdks.find((sdk) => sdk.id === id);
  if (!found) throw new Error(`unknown SDK language: ${id}`);
  return found;
}

/** The shared storage key for the reader's language, used by every tab group. */
export const LANGUAGE_GROUP_ID = "tollway-language";
