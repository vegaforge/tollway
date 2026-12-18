"""Tests for tollway.route_table."""

from __future__ import annotations

import pytest

from tollway.errors import TollwayError
from tollway.route_table import RouteTable, normalize_path

# ---------------------------------------------------------------------------
# normalize_path
# ---------------------------------------------------------------------------


def test_normalize_path_strips_query() -> None:
    assert normalize_path("/foo/bar?x=1") == "/foo/bar"


def test_normalize_path_strips_fragment() -> None:
    assert normalize_path("/foo#section") == "/foo"


def test_normalize_path_trims_trailing_slash() -> None:
    assert normalize_path("/foo/") == "/foo"


def test_normalize_path_keeps_root() -> None:
    assert normalize_path("/") == "/"


def test_normalize_path_decodes_unreserved_pct() -> None:
    # %41 is 'A', an unreserved character
    assert normalize_path("/%41") == "/A"


def test_normalize_path_uppercases_reserved_pct() -> None:
    # %2f is '/', not unreserved -- kept as %2F
    assert normalize_path("/%2f") == "/%2F"


def test_normalize_path_rejects_invalid_pct() -> None:
    with pytest.raises(TollwayError) as exc_info:
        normalize_path("/bad%GGpath")
    assert exc_info.value.code == "policy-blocked"


def test_normalize_path_rejects_relative() -> None:
    with pytest.raises(TollwayError) as exc_info:
        normalize_path("relative")
    assert exc_info.value.code == "policy-blocked"


# ---------------------------------------------------------------------------
# Minimal valid config helper
# ---------------------------------------------------------------------------

SIMPLE_CONFIG = {
    "amount": "100",
    "asset": "USDC",
    "payTo": "GCDEF",
    "network": "testnet",
}


# ---------------------------------------------------------------------------
# Construction validation
# ---------------------------------------------------------------------------


def test_rejects_unknown_method() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"BREW /coffee": SIMPLE_CONFIG})
    assert exc_info.value.code == "policy-blocked"
    assert "unknown method" in exc_info.value.message


def test_rejects_missing_method_separator() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"/no-method": SIMPLE_CONFIG})
    assert exc_info.value.code == "policy-blocked"


def test_rejects_invalid_path_pattern() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"GET relative": SIMPLE_CONFIG})
    assert exc_info.value.code == "policy-blocked"


def test_rejects_path_with_query() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"GET /foo?x=1": SIMPLE_CONFIG})
    assert exc_info.value.code == "policy-blocked"


def test_rejects_invalid_amount() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"GET /foo": {**SIMPLE_CONFIG, "amount": "1.5"}})
    assert exc_info.value.code == "invalid-amount"


def test_rejects_duplicate_keys() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable(
            {
                "GET /foo": SIMPLE_CONFIG,
                "get /foo": SIMPLE_CONFIG,
            }
        )
    assert exc_info.value.code == "policy-blocked"
    assert "duplicate" in exc_info.value.message


def test_rejects_ambiguous_overlap() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable(
            {
                "GET /api/:id": SIMPLE_CONFIG,
                "GET /api/:name": SIMPLE_CONFIG,
            }
        )
    assert exc_info.value.code == "policy-blocked"
    assert "ambiguous" in exc_info.value.message


def test_rejects_invalid_param_name() -> None:
    with pytest.raises(TollwayError) as exc_info:
        RouteTable({"GET /a/:123bad": SIMPLE_CONFIG})
    assert exc_info.value.code == "policy-blocked"


def test_accepts_dynamic_price_function() -> None:
    fn = lambda: "100"  # noqa: E731
    table = RouteTable({"GET /foo": {**SIMPLE_CONFIG, "amount": fn}})
    assert table.list()[0].amount is fn


# ---------------------------------------------------------------------------
# Matching precedence
# ---------------------------------------------------------------------------


def test_exact_over_param() -> None:
    table = RouteTable(
        {
            "GET /api/:id": {**SIMPLE_CONFIG, "payTo": "param"},
            "GET /api/exact": {**SIMPLE_CONFIG, "payTo": "exact"},
        }
    )
    m = table.match("GET", "/api/exact")
    assert m is not None
    assert m.config["payTo"] == "exact"


def test_longer_static_prefix_wins() -> None:
    table = RouteTable(
        {
            "GET /api/v1/:id": {**SIMPLE_CONFIG, "payTo": "v1"},
            "GET /api/:ver/:id": {**SIMPLE_CONFIG, "payTo": "generic"},
        }
    )
    m = table.match("GET", "/api/v1/42")
    assert m is not None
    assert m.config["payTo"] == "v1"


def test_method_must_match() -> None:
    table = RouteTable({"GET /foo": SIMPLE_CONFIG})
    assert table.match("POST", "/foo") is None


def test_method_case_insensitive() -> None:
    table = RouteTable({"GET /foo": SIMPLE_CONFIG})
    m = table.match("get", "/foo")
    assert m is not None


# ---------------------------------------------------------------------------
# Pass-through for unmatched requests
# ---------------------------------------------------------------------------


def test_unmatched_returns_none() -> None:
    table = RouteTable({"GET /paid": SIMPLE_CONFIG})
    assert table.match("GET", "/free") is None


def test_empty_table_always_pass_through() -> None:
    table = RouteTable({})
    assert table.match("GET", "/anything") is None


def test_root_matches_root() -> None:
    table = RouteTable({"GET /": SIMPLE_CONFIG})
    m = table.match("GET", "/")
    assert m is not None
    assert m.resource == "/"


def test_resource_uses_canonical_path() -> None:
    table = RouteTable({"GET /api/:id": SIMPLE_CONFIG})
    m = table.match("GET", "/api/42?ignored=1")
    assert m is not None
    assert m.resource == "/api/42"


def test_config_resource_override() -> None:
    table = RouteTable(
        {"GET /items/:id": {**SIMPLE_CONFIG, "resource": "/items/template"}}
    )
    m = table.match("GET", "/items/99")
    assert m is not None
    assert m.config["resource"] == "/items/template"


# ---------------------------------------------------------------------------
# list()
# ---------------------------------------------------------------------------


def test_list_returns_all_entries() -> None:
    table = RouteTable(
        {
            "GET /a": SIMPLE_CONFIG,
            "POST /b": SIMPLE_CONFIG,
        }
    )
    entries = table.list()
    keys = {e.key for e in entries}
    assert keys == {"GET /a", "POST /b"}


def test_list_includes_accepts() -> None:
    table = RouteTable(
        {
            "GET /multi": {
                "accepts": [
                    {
                        "amount": "50",
                        "asset": "USDC",
                        "payTo": "GA1",
                        "network": "testnet",
                    },
                    {
                        "amount": "100",
                        "asset": "XLM",
                        "payTo": "GA2",
                        "network": "mainnet",
                    },
                ]
            }
        }
    )
    entries = table.list()
    assert len(entries[0].accepts) == 2
