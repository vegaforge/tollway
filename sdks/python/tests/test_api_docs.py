"""Ensure generated Python API reference MDX stays in sync with docstrings (#429)."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

SDK_ROOT = Path(__file__).resolve().parents[1]
GENERATOR = SDK_ROOT / "scripts" / "generate_api_docs.py"


def test_python_api_reference_is_up_to_date() -> None:
    proc = subprocess.run(
        [sys.executable, str(GENERATOR), "--check"],
        cwd=SDK_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
