"""Load, migrate and strictly validate Tollway policy files."""
from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Iterator, Literal

from jsonschema import Draft202012Validator
from jsonschema.exceptions import ValidationError, best_match

CURRENT_VERSION = 1
SCHEMA_PATH = Path(__file__).with_name("policy.schema.json")

Kind = Literal["read", "json", "validation"]


class PolicyLoadError(Exception):
    def __init__(self, kind: Kind, issues: list[str]) -> None:
        self.kind = kind
        self.issues = issues
        super().__init__(f"policy {kind} error: " + "; ".join(issues))


def migrate(document: Any) -> Any:
    """Unversioned and version 0 become version 1. Anything else is left for validation."""
    if not isinstance(document, dict):
        return document
    if "policyVersion" not in document:
        return {**document, "policyVersion": CURRENT_VERSION}
    version = document["policyVersion"]
    # bool is an int in Python (False == 0), but not in the TypeScript loader
    if not isinstance(version, bool) and version == 0:
        return {**document, "policyVersion": CURRENT_VERSION}
    return document


def _path(parts: list[Any]) -> str:
    out = ""
    for part in parts:
        out += f"[{part}]" if isinstance(part, int) else f".{part}" if out else str(part)
    return out or "(root)"


def _describe(error: ValidationError) -> Iterator[str]:
    if error.context:  # anyOf / oneOf: report the closest branch
        yield from _describe(best_match(error.context))
        return
    parts = list(error.absolute_path)
    if error.validator == "additionalProperties" and error.validator_value is False:
        known = error.schema.get("properties", {})
        unknown = [k for k in error.instance if k not in known]
        if unknown and not error.schema.get("patternProperties"):
            for key in unknown:
                yield f"{_path(parts + [key])}: unknown key"
            return
    yield f"{_path(parts)}: {error.message}"


def validate(document: Any, schema: dict[str, Any]) -> None:
    errors = Draft202012Validator(schema).iter_errors(document)
    issues = sorted(issue for error in errors for issue in _describe(error))
    if issues:
        raise PolicyLoadError("validation", issues)


def parse_policy(document: Any, model: Any, schema: dict[str, Any] | None = None) -> Any:
    """Return `model` built from the document, after migration and validation."""
    if schema is None:
        schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
    migrated = migrate(document)
    validate(migrated, schema)
    return model.model_validate(migrated)


def _reject_constant(value: str) -> None:
    raise ValueError(f"{value} is not valid JSON")


def load_policy(path: str | Path, model: Any, schema: dict[str, Any] | None = None) -> Any:
    try:
        text = Path(path).read_text(encoding="utf-8")
    except (OSError, UnicodeError) as exc:
        raise PolicyLoadError("read", [str(exc)]) from exc
    try:
        document = json.loads(text, parse_constant=_reject_constant)
    except ValueError as exc:
        raise PolicyLoadError("json", [str(exc)]) from exc
    return parse_policy(document, model, schema)
