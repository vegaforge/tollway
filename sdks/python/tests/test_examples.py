"""CI test ensuring every runnable example in sdks/python/examples/ succeeds (#429)."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import pytest

EXAMPLES_DIR = Path(__file__).resolve().parents[1] / "examples"
EXAMPLE_FILES = sorted(EXAMPLES_DIR.glob("*.py"))


def test_examples_directory_is_populated() -> None:
    names = {p.name for p in EXAMPLE_FILES}
    expected = {
        "agent_pay.py",
        "fastapi_service.py",
        "langchain_agent.py",
        "llamaindex_agent.py",
        "openai_agents_agent.py",
    }
    assert expected.issubset(names), f"missing examples: {expected - names}"


@pytest.mark.parametrize("example", EXAMPLE_FILES, ids=[p.name for p in EXAMPLE_FILES])
def test_example_runs_cleanly(example: Path) -> None:
    proc = subprocess.run(
        [sys.executable, str(example)],
        capture_output=True,
        text=True,
        check=False,
        timeout=30,
    )
    assert proc.returncode == 0, (
        f"{example.name} exited with {proc.returncode}:\n"
        f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
    )
