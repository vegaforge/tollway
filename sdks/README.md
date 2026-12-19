# SDKs

Language SDKs for Tollway live here, one directory per language. Each SDK is
owned by its own toolchain and owns its own `scripts/preflight.sh`, which the
repository preflight calls. See [mise.toml](../mise.toml) for the pinned
versions and [CONTRIBUTING.md](../CONTRIBUTING.md) for installation.

| Directory | Language | Status |
| --- | --- | --- |
| `go/` | Go | Scaffolded, gates in CI |
| `python/` | Python | Scaffolded, gates in progress |
| `rust/` | Rust | Early crate with gates in CI: builds and is tested, but cannot pay a live service yet |

A directory without `scripts/preflight.sh` is skipped with a message until its
scaffold lands. The dispatcher is covered by `scripts/tests/test_sdk_preflight.py`.
