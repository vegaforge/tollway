# SDKs

Language SDKs for Tollway live here, one directory per language. Each SDK is
owned by its own toolchain and owns its own `scripts/preflight.sh`, which the
repository preflight calls. See [mise.toml](../mise.toml) for the pinned
versions and [CONTRIBUTING.md](../CONTRIBUTING.md) for installation.

| Directory | Language | Status |
| --- | --- | --- |
| `python/` | Python | Scaffolded, gates in progress |
| `rust/` | Rust | Minimal scaffold (x402, MPP charge and channel, receipt store), unverified |

A directory without `scripts/preflight.sh` is skipped with a message until its
scaffold lands. The dispatcher is covered by `scripts/tests/test_sdk_preflight.py`.
