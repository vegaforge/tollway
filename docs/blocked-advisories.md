# Blocked dependency advisories

This page tracks Dependabot advisories that cannot be fixed in this repository
yet. The alerts stay open on purpose. Do not dismiss them, do not add a scanner
exception, and do not widen an override to silence them. A fix lands only when
the upstream dependency allows it.

## `mcp` and `wcmatch` through Semgrep

| Item | State |
| --- | --- |
| Advisories | `mcp`: 1 high and 4 medium; `wcmatch`: 1 medium |
| Fixed releases | `mcp` 1.30.0, `wcmatch` 11.2 |
| Pulled in by | `semgrep` from `.github/security/requirements.in` and hash-pinned `.github/security/requirements.txt` |
| Blocker | Semgrep 1.189.0, the latest release, pins `mcp==1.29.0` and `wcmatch~=8.3`. The fixed releases are outside those ranges. |
| Scope | CI scanner environment only. Neither package ships in Tollway or in an SDK. |

When Semgrep allows `mcp>=1.30.0` and `wcmatch>=11.2`, bump the direct pins in
`.github/security/requirements.in`, then regenerate the hash-pinned
`.github/security/requirements.txt` on Python 3.12:

```bash
cd .github/security
pip-compile --generate-hashes --allow-unsafe --strip-extras requirements.in
```

Commit both files together and confirm Dependabot closes every alert in this
group.

## `minimatch` through TypeDoc and Stryker

| Item | State |
| --- | --- |
| Advisories | 2 medium |
| Fixed release | `minimatch` 11.0.8 |
| Pulled in by | `typedoc` 0.28.20 for the docs API reference and `@stryker-mutator/core` for mutation testing |
| Blocker | Both tools require `minimatch` 10. Version 11 removes `matchOne`, which TypeDoc calls, so an override breaks the docs build. |
| Scope | Build tools that match this repository's own patterns. `minimatch` is not in a published runtime dependency. |

When TypeDoc and Stryker allow `minimatch` 11.0.8 or later, update the tools,
or add an override only at that point. Then confirm the docs API reference and
mutation test run still pass and the alerts close.

## Closing this page

Close issue #498 only when no alert in the tables above is open in Dependabot.
Keep the history here until then so a future contributor does not mistake an
open alert for a forgotten fix.
