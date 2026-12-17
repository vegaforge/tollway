import json
from pathlib import Path

import pytest

from tollway.policy_loader import PolicyLoadError, load_policy, migrate, parse_policy

# A stand-in schema for loader behaviour, not the real policy fields
SCHEMA = {
    "type": "object",
    "additionalProperties": False,
    "required": ["policyVersion"],
    "properties": {
        "policyVersion": {"const": 1},
        "budgets": {
            "type": "object",
            "additionalProperties": False,
            "properties": {"daily": {"type": "string"}},
        },
    },
}


class Model:
    @staticmethod
    def model_validate(data):
        return data


def issues(document):
    with pytest.raises(PolicyLoadError) as caught:
        parse_policy(document, Model, SCHEMA)
    assert caught.value.kind == "validation"
    return caught.value.issues


def test_migrates_unversioned():
    assert migrate({})["policyVersion"] == 1


def test_migrates_version_0_without_mutating_input():
    original = {"policyVersion": 0}
    assert migrate(original)["policyVersion"] == 1
    assert original["policyVersion"] == 0


@pytest.mark.parametrize("version", [2, "0", False, True, None])
def test_refuses_unknown_versions(version):
    assert issues({"policyVersion": version})[0].startswith("policyVersion:")


def test_unknown_key_names_full_path():
    assert issues({"budgets": {"dialy": "1"}}) == ["budgets.dialy: unknown key"]


def test_wrong_type_names_path():
    assert issues({"budgets": {"daily": 1}})[0].startswith("budgets.daily:")


@pytest.mark.parametrize(
    "text,kind", [("{", "json"), ('{"a": NaN}', "json"), (None, "read")]
)
def test_error_kinds(tmp_path, text, kind):
    path = tmp_path / "policy.json"
    if text is not None:
        path.write_text(text)
    with pytest.raises(PolicyLoadError) as caught:
        load_policy(path, Model, SCHEMA)
    assert caught.value.kind == kind


PUBLISHED_SCHEMA = json.loads(
    (Path(__file__).parents[3] / "packages/core/schema/policy.schema.json").read_text(
        "utf-8"
    )
)


def test_published_schema_accepts_a_policy_and_refuses_a_typo():
    policy = {"budgets": {"daily": "1000000"}}
    assert parse_policy(policy, Model, PUBLISHED_SCHEMA) == {
        **policy,
        "policyVersion": 1,
    }
    with pytest.raises(PolicyLoadError) as caught:
        parse_policy({"budgets": {"dialy": "1"}}, Model, PUBLISHED_SCHEMA)
    assert caught.value.issues == ["budgets.dialy: unknown key"]
