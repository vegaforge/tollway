---
date: 2026-12-18
feature: Language tabs and per-language quickstarts in the docs site
scope: feat
packages: []
scenario-impact: none
---

# Language tabs and per-language quickstarts

The docs site now has a `<CodeTabs>` component for code samples in more than one language (#402). A tab appears only for a language that has a sample on that page, so there are no empty tabs. The reader's choice is stored once for the whole site, so picking Python on one page keeps Python selected on every other page and after a reload, and the tabs work from the keyboard through Fumadocs' tab list.

`/docs/sdks` lists each SDK with its status (planned, preview or stable), package name and install command, and every language has a quickstart page under it, each marked preview. The Python quickstart runs: `sdks/python/tests/test_docs_snippets.py` extracts its code blocks and runs them, and checks every name they import, so a rename in the SDK breaks the build before it breaks a reader. The SDK registry is `apps/web/src/lib/sdks.ts`.

A Playwright suite for the docs site (`apps/web/e2e`) covers the tabs and runs axe on four pages in the light and dark themes. It found a real defect: the default code highlighting colors failed the WCAG AA contrast check on every code block on the site. The site now uses the high-contrast variants of the same themes, with one comment color darkened in the light theme. The suite runs in the existing browser-test CI job.
