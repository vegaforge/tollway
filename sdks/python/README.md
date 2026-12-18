# vegaforge-tollway (Python)

The Python SDK for Tollway: core types, RFC 8785 canonical JSON, offer hashing,
header codecs, receipt signing and strict verification (Ed25519, ES256, key sets,
and hash-chained receipt logs), policy engine with IANA calendar budgets and
reservations, paying `httpx` client, server gate with ASGI/FastAPI, WSGI/Flask
and Django adapters, and optional LangChain, LlamaIndex, and OpenAI Agents SDK
integrations.

Supported Python versions: 3.11 through 3.14. The distribution name on PyPI is
`vegaforge-tollway`, and the import package lives at `src/tollway/`.

## Installation

```bash
pip install vegaforge-tollway
# Optional extras (never imported by core `import tollway`):
pip install "vegaforge-tollway[http]"
pip install "vegaforge-tollway[flask]"
pip install "vegaforge-tollway[django]"
pip install "vegaforge-tollway[telemetry]"
pip install "vegaforge-tollway[langchain]"
pip install "vegaforge-tollway[llamaindex]"
pip install "vegaforge-tollway[openai-agents]"
```

## Examples

Runnable offline examples (executed in CI against a local gate and mock
facilitator) live under `examples/`:

- `examples/agent_pay.py`: paying `httpx` agent with policy and `SqliteReceiptStore`
- `examples/fastapi_service.py`: ASGI/FastAPI paid service with `PaywallASGIMiddleware`
- `examples/langchain_agent.py`: LangChain `paid_fetch` tool + spend callback handler
- `examples/llamaindex_agent.py`: LlamaIndex `paid_fetch` tool + spend callback handler
- `examples/openai_agents_agent.py`: OpenAI Agents SDK `paid_fetch` tool + `TollwayRunHooks`

## Development

The toolchain is pinned at the repository root in `mise.toml`. From `sdks/python`:

```bash
uv sync --frozen
./scripts/preflight.sh
```

Preflight runs `ruff format --check`, `ruff check`, `mypy --strict`, `pytest`
(including conformance vectors, offline agent integrations, Hypothesis
differential tests against `@vegaforge/tollway-core` via
`scripts/spec/ts-oracle.mjs`, runnable examples, docs snippets, and API
reference drift checks) and `uv build`.

To regenerate the Python API reference after editing docstrings:

```bash
uv run python scripts/generate_api_docs.py
```

To run `mutmut` mutation testing on the codec and policy modules:

```bash
uv run mutmut run
```

See [CHANGELOG.md](CHANGELOG.md) for release history and
[docs/adr/ADR-2026-12-17-python-sdk.md](../../docs/adr/ADR-2026-12-17-python-sdk.md)
for versioning and release rules.

Licensed under the Apache License 2.0; see [LICENSE](LICENSE) and the full text
at the repository root.
