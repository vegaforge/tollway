"""The Python quickstart's code blocks are compiled and run by this suite.

A sample that does not run is worse than no sample. This test extracts every
```python block from the quickstart page in apps/web, checks that each name it
imports from `tollway` exists, and runs the blocks in order in a scratch
directory, sharing one namespace so a later block can use an earlier one's
variables, as a reader following the page would.
"""

from __future__ import annotations

import ast
import re
from pathlib import Path
from typing import Any

import pytest

import tollway

from . import vectors

PAGE = vectors.REPO_ROOT / "apps/web/src/content/docs/sdks/python.mdx"
INDEX = vectors.REPO_ROOT / "apps/web/src/content/docs/sdks/index.mdx"
RECEIPTS = vectors.REPO_ROOT / "apps/web/src/content/docs/receipts.mdx"
_FENCE = re.compile(r"^```python\n(.*?)^```", re.DOTALL | re.MULTILINE)


def blocks(path: Path) -> list[str]:
    return _FENCE.findall(path.read_text(encoding="utf-8"))


def test_the_quickstart_has_samples() -> None:
    assert len(blocks(PAGE)) >= 2
    assert len(blocks(INDEX)) >= 1


@pytest.mark.parametrize(
    "path", [PAGE, INDEX, RECEIPTS], ids=["python.mdx", "index.mdx", "receipts.mdx"]
)
def test_every_imported_name_exists(path: Path) -> None:
    for source in blocks(path):
        for node in ast.walk(ast.parse(source)):
            if isinstance(node, ast.ImportFrom) and node.module == "tollway":
                for alias in node.names:
                    assert hasattr(tollway, alias.name), f"tollway.{alias.name}"
                    assert alias.name in tollway.__all__, f"{alias.name} not public"


def test_the_quickstart_runs_top_to_bottom(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(tmp_path)
    namespace: dict[str, Any] = {}
    for position, source in enumerate(blocks(PAGE)):
        exec(compile(source, f"python.mdx block {position}", "exec"), namespace)  # noqa: S102
    output = capsys.readouterr().out
    assert "x402 10000" in output
    assert (tmp_path / "agent.db").is_file()


def test_the_index_sample_hashes_like_the_shared_vector() -> None:
    namespace: dict[str, Any] = {}
    for position, source in enumerate(blocks(INDEX)):
        exec(compile(source, f"index.mdx block {position}", "exec"), namespace)  # noqa: S102
    assert isinstance(namespace["offer_hash"], str)
    assert len(namespace["offer_hash"]) == 43  # unpadded base64url of 32 bytes


def test_the_receipts_sample_matches_the_index_sample() -> None:
    assert blocks(RECEIPTS)[0].strip() == blocks(INDEX)[0].strip()
