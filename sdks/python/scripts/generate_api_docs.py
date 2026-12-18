#!/usr/bin/env python3
"""Generate the Python SDK API reference MDX page from docstrings (#429).

Usage:
    uv run python scripts/generate_api_docs.py          # write python-api.mdx
    uv run python scripts/generate_api_docs.py --check  # fail if out of date
"""

from __future__ import annotations

import importlib
import inspect
import sys
from pathlib import Path
from typing import Any

SDK_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = SDK_ROOT.parents[1]
OUTPUT_PATH = REPO_ROOT / "apps/web/src/content/docs/sdks/python-api.mdx"

MODULES: list[tuple[str, str]] = [
    ("tollway", "Core package (`tollway`)"),
    ("tollway.policy", "Policy engine (`tollway.policy`)"),
    ("tollway.receipt", "Receipts & receipt logs (`tollway.receipt`)"),
    ("tollway.client", "Paying HTTP client (`tollway.client`)"),
    ("tollway.gate", "Paywall gate (`tollway.gate`)"),
    ("tollway.asgi", "ASGI / FastAPI middleware (`tollway.asgi`)"),
    ("tollway.wsgi", "WSGI / Flask middleware (`tollway.wsgi`)"),
    ("tollway.django_middleware", "Django middleware (`tollway.django_middleware`)"),
    ("tollway.integrations", "Agent integrations core (`tollway.integrations`)"),
    (
        "tollway.integrations.langchain",
        "LangChain integration (`tollway.integrations.langchain`)",
    ),
    (
        "tollway.integrations.llamaindex",
        "LlamaIndex integration (`tollway.integrations.llamaindex`)",
    ),
    (
        "tollway.integrations.openai_agents",
        "OpenAI Agents SDK integration (`tollway.integrations.openai_agents`)",
    ),
]


def _escape_mdx(text: str) -> str:
    """Escape characters that MDX would otherwise parse as JSX tags or expressions."""
    return (
        text.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace("{", "\\{")
        .replace("}", "\\}")
    )


def _first_paragraph(obj: Any) -> str:
    doc = inspect.getdoc(obj)
    if not doc:
        return ""
    return " ".join(doc.split("\n\n", 1)[0].splitlines()).strip()


def _format_signature(name: str, obj: Any) -> str:
    if inspect.isclass(obj):
        try:
            sig = str(inspect.signature(obj))
            return f"class {name}{sig}"
        except (TypeError, ValueError):
            return f"class {name}"
    if callable(obj):
        try:
            sig = str(inspect.signature(obj))
            prefix = "async def " if inspect.iscoroutinefunction(obj) else "def "
            return f"{prefix}{name}{sig}"
        except (TypeError, ValueError):
            return f"def {name}(...)"
    return f"{name}: {type(obj).__name__}"


def _public_names(module: Any) -> list[str]:
    exported = getattr(module, "__all__", None)
    if isinstance(exported, (list, tuple)):
        return sorted(str(item) for item in exported)
    return sorted(
        name
        for name, member in inspect.getmembers(module)
        if not name.startswith("_")
        and getattr(member, "__module__", None) == module.__name__
    )


def render_api_mdx() -> str:
    """Render the complete Python SDK API reference MDX document."""
    lines: list[str] = [
        "---",
        "title: Python API reference",
        "description: Generated reference for every public symbol in vegaforge-tollway",
        "---",
        "",
        "This reference is generated directly from Python docstrings and types by",
        "`sdks/python/scripts/generate_api_docs.py`. Run",
        "`uv run python scripts/generate_api_docs.py --check` in `sdks/python`",
        "to verify it matches the source.",
        "",
        "Back to the [Python guide](/docs/sdks/python).",
        "",
    ]

    for mod_name, heading in MODULES:
        mod = importlib.import_module(mod_name)
        lines.append(f"## {heading}")
        lines.append("")
        mod_doc = _first_paragraph(mod)
        if mod_doc:
            lines.append(_escape_mdx(mod_doc))
            lines.append("")

        names = _public_names(mod)
        for name in names:
            if name == "__version__":
                continue
            obj = getattr(mod, name, None)
            if obj is None:
                continue
            sig = _format_signature(name, obj)
            doc = _first_paragraph(obj)
            lines.append(f"### `{name}`")
            lines.append("")
            lines.append("```python")
            lines.append(sig)
            lines.append("```")
            lines.append("")
            if doc:
                lines.append(_escape_mdx(doc))
                lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def main(argv: list[str]) -> int:
    rendered = render_api_mdx()
    if "--check" in argv:
        if not OUTPUT_PATH.is_file():
            print(f"Missing generated API reference: {OUTPUT_PATH}", file=sys.stderr)
            return 1
        current = OUTPUT_PATH.read_text(encoding="utf-8")
        if current != rendered:
            print(
                f"{OUTPUT_PATH} is out of date. Run "
                "`uv run python scripts/generate_api_docs.py` in sdks/python.",
                file=sys.stderr,
            )
            return 1
        print(f"Python API reference is up to date ({OUTPUT_PATH}).")
        return 0

    OUTPUT_PATH.write_text(rendered, encoding="utf-8")
    print(f"Wrote {OUTPUT_PATH} ({len(rendered.splitlines())} lines).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
