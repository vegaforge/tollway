from __future__ import annotations

from pathlib import Path

import pytest

from tollway import __version__

from . import vectors


def test_package_imports() -> None:
    assert __version__ == "0.1.0"


def test_repo_root_contains_the_sdk() -> None:
    assert vectors.repo_root() == vectors.REPO_ROOT
    assert (vectors.REPO_ROOT / "sdks" / "python" / "pyproject.toml").is_file()


def test_vector_paths_are_inside_spec_vectors() -> None:
    assert vectors.VECTORS_DIR == vectors.REPO_ROOT / "spec" / "vectors"
    with pytest.raises(FileNotFoundError, match="conformance vector not found"):
        vectors.vector_path("does-not-exist.json")
    with pytest.raises(ValueError, match="plain file names"):
        vectors.vector_path("../pyproject.toml")


def test_load_vector_parses_json_from_the_repository(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    (tmp_path / "scaffold.json").write_text(
        '{"name": "scaffold", "ok": true}', encoding="utf-8"
    )
    monkeypatch.setattr(vectors, "VECTORS_DIR", tmp_path)
    assert vectors.load_vector("scaffold.json") == {"name": "scaffold", "ok": True}
