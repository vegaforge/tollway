# vegaforge-tollway (Python)

The Python SDK for Tollway. This is a scaffold: the package imports, is typed
strictly, and loads the shared conformance vectors, but no Tollway feature has
landed yet.

Supported Python versions: 3.11 through 3.14. The module lives at
`src/tollway/`, so `import tollway` resolves to this SDK and never to another
file named `tollway`. The distribution name on PyPI is `vegaforge-tollway`.

## Development

The toolchain is pinned at the repository root in `mise.toml`. From `sdks/python`:

```bash
uv sync --frozen
./scripts/preflight.sh
```

Preflight runs `ruff format --check`, `ruff check`, `mypy --strict`, `pytest`
and a wheel build. The root `./scripts/preflight.sh` calls this script for the
Python SDK. `uv.lock` is committed; no install-time scripts or build hooks are
allowed beyond the `hatchling` build backend.

Tests reach the repository's conformance vectors through
`tests/vectors.py`. The vectors stay in `spec/vectors/` at the repository root
and are never copied into the SDK.

Licensed under the Apache License 2.0; see [LICENSE](LICENSE) and the full text
at the repository root.
