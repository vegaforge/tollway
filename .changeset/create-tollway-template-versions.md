---
"create-tollway": patch
---

Fix `create-tollway` overwriting a scaffolded project's framework version with a stale constant instead of the version the template itself declares. `--yes` alone now scaffolds the defaults instead of exiting with no output, the final message names the template and directory actually chosen, and the template/package-manager prompts are validated like the flags.
