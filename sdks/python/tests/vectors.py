"""Locate the repository root and load shared conformance vectors.

The vectors live at spec/vectors/ in the repository, never inside this SDK.
The canonical/Ed25519 vector now lives beside the others in spec/vectors/.
Later issues load them from here so every language tests the same bytes.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any


def _find_repo_root() -> Path:
    here = Path(__file__).resolve()
    for parent in here.parents:
        if (parent / "sdks" / "python").is_dir() and (parent / "spec").is_dir():
            return parent
    return here.parents[3]


REPO_ROOT = _find_repo_root()
VECTORS_DIR = REPO_ROOT / "spec" / "vectors"
LEGACY_VECTOR_DIR = REPO_ROOT / "docs" / "receipt-vectors"


def repo_root() -> Path:
    """Return the repository root that contains both sdks/ and spec/."""
    if not (REPO_ROOT / "sdks" / "python").is_dir():
        raise FileNotFoundError(f"repository root not found at {REPO_ROOT}")
    return REPO_ROOT


def vector_path(name: str) -> Path:
    """Return the path of one conformance vector in spec/vectors or its old location."""
    if Path(name).name != name:
        raise ValueError("vector names must be plain file names")
    for candidate in (VECTORS_DIR / name, LEGACY_VECTOR_DIR / name):
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(f"conformance vector not found: {VECTORS_DIR / name}")


def parse_json(text: str) -> Any:  # noqa: ANN401 - JSON values are arbitrary
    """Parse JSON and reject duplicate keys, which canonicalization forbids."""

    def reject_duplicates(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate JSON key: {key}")
            result[key] = value
        return result

    return json.loads(text, object_pairs_hook=reject_duplicates)


def load_vector(name: str) -> Any:  # noqa: ANN401 - vectors are arbitrary JSON
    """Parse one conformance vector. Duplicate keys in JSON are rejected."""
    return parse_json(vector_path(name).read_text(encoding="utf-8"))
