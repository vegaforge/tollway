"""Hypothesis strategies for Tollway property and differential tests (#428).

Provides schema-valid strategies for:
- canonical JSON values
- payment offers
- v1 and v2 receipt bodies
- policy documents (calendar budgets across timezones, rolling windows,
  per-service/per-resource caps, rate limits, anomaly stops, dry-run mode)
- ordered spend histories

And separate invalid-input strategies to verify that Python and TypeScript
reject malformed inputs alike.
"""

from __future__ import annotations

from datetime import UTC, datetime, timedelta
from typing import Any, Literal

from hypothesis import strategies as st

_SURROGATE_CAT: tuple[Literal["Cs"]] = ("Cs",)

_SAFE_TEXT = st.text(
    alphabet=st.characters(
        blacklist_categories=_SURROGATE_CAT,  # avoid lone surrogates in valid strings
        min_codepoint=0x20,
        max_codepoint=0x2600,
    ),
    min_size=1,
    max_size=24,
)

_ASCII_ID = st.text(
    alphabet="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.",
    min_size=1,
    max_size=20,
)

_AMOUNT_STR = st.integers(min_value=0, max_value=10**12).map(str)
_POS_AMOUNT_STR = st.integers(min_value=1, max_value=10**9).map(str)
_SMALL_AMOUNT_STR = st.integers(min_value=1, max_value=500).map(str)

_NETWORKS = st.sampled_from(["testnet", "mainnet"])
_MODELS = st.sampled_from(["x402", "mpp-charge", "mpp-channel"])
_HTTP_METHODS = st.sampled_from(["GET", "POST", "PUT", "PATCH", "DELETE"])
_TIMEZONES = st.sampled_from(
    ["UTC", "America/New_York", "Europe/London", "Asia/Tokyo", "Pacific/Auckland"]
)
_ASSETS = st.sampled_from(
    [
        "USDC:GA5Z",
        "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
        "XLM",
    ]
)
_PAYEES = st.sampled_from(["GSERVICE_A", "GSERVICE_B", "GPAYEE_ONE"])
_RESOURCES = st.sampled_from(
    [
        "/api/quotes",
        "/api/quotes/latest",
        "/api/search",
        "https://api.example.test/v1/data",
    ]
)
_HEX64 = st.text(alphabet="0123456789abcdef", min_size=64, max_size=64)
_B64URL_43 = st.text(
    alphabet="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
    min_size=43,
    max_size=43,
)

_BASE_EPOCH = datetime(2026, 3, 1, 0, 0, 0, tzinfo=UTC)


def _fmt_iso(dt: datetime) -> str:
    return dt.strftime("%Y-%m-%dT%H:%M:%S.") + f"{dt.microsecond // 1000:03d}Z"


@st.composite
def canonical_json_values(draw: st.DrawFn) -> Any:
    """Valid I-JSON values accepted by RFC 8785 canonicalization."""
    leaf: st.SearchStrategy[Any] = st.one_of(
        st.none(),
        st.booleans(),
        st.integers(min_value=-(2**53) + 1, max_value=(2**53) - 1),
        st.floats(
            min_value=-1e12,
            max_value=1e12,
            allow_nan=False,
            allow_infinity=False,
            allow_subnormal=False,
        ),
        st.text(
            alphabet=st.characters(blacklist_categories=_SURROGATE_CAT),
            max_size=16,
        ),
    )
    return draw(
        st.recursive(
            leaf,
            lambda children: st.one_of(
                st.lists(children, max_size=4),
                st.dictionaries(
                    st.text(
                        alphabet=st.characters(blacklist_categories=_SURROGATE_CAT),
                        max_size=12,
                    ),
                    children,
                    max_size=5,
                ),
            ),
            max_leaves=12,
        )
    )


@st.composite
def valid_offers(draw: st.DrawFn) -> dict[str, Any]:
    """Schema-valid PaymentOffer dicts matching TS ``PaymentOffer``."""
    models = draw(st.lists(_MODELS, min_size=1, max_size=3, unique=True))
    offer: dict[str, Any] = {
        "resource": draw(_RESOURCES),
        "amount": draw(_AMOUNT_STR),
        "asset": draw(_ASSETS),
        "payTo": draw(_PAYEES),
        "network": draw(_NETWORKS),
        "models": models,
    }
    if draw(st.booleans()):
        offer["mppSessionSupported"] = draw(st.booleans())
    if draw(st.booleans()):
        offer["facilitatorUrl"] = "https://facilitator.example.test"
    return offer


@st.composite
def valid_receipt_bodies(draw: st.DrawFn) -> dict[str, Any]:
    """Schema-valid v1 or v2 receipt bodies with matching settlement kind."""
    version = draw(st.sampled_from([1, 2]))
    model = draw(_MODELS)
    if model == "mpp-channel":
        settlement: dict[str, Any] = {
            "kind": "channel-commitment",
            "channelId": draw(_ASCII_ID),
            "sequence": draw(st.integers(min_value=0, max_value=10_000)),
        }
    else:
        settlement = {
            "kind": "transaction",
            "txHash": draw(_HEX64),
        }

    issued_dt = _BASE_EPOCH + timedelta(
        seconds=draw(st.integers(min_value=0, max_value=86400 * 120))
    )
    body: dict[str, Any] = {
        "version": version,
        "id": f"rcpt-{draw(_ASCII_ID)}",
        "payer": f"GPAYER_{draw(_ASCII_ID)}",
        "payee": draw(_PAYEES),
        "amount": draw(_AMOUNT_STR),
        "asset": draw(_ASSETS),
        "resource": draw(_RESOURCES),
        "model": model,
        "settlement": settlement,
        "network": draw(_NETWORKS),
        "issuedAt": _fmt_iso(issued_dt),
    }
    if version == 2:
        body["offerHash"] = draw(_B64URL_43)
        body["method"] = draw(_HTTP_METHODS)
        if draw(st.booleans()):
            ttl_sec = draw(st.integers(min_value=1, max_value=86400))
            body["expiresAt"] = _fmt_iso(issued_dt + timedelta(seconds=ttl_sec))
    return body


@st.composite
def valid_policies(draw: st.DrawFn) -> dict[str, Any]:
    """Schema-valid Tollway policy documents."""
    policy: dict[str, Any] = {"policyVersion": 1}
    if draw(st.booleans()):
        policy["mode"] = draw(st.sampled_from(["enforce", "dry-run"]))

    if draw(st.booleans()):
        budgets: dict[str, Any] = {}
        for field in ("daily", "weekly", "monthly", "total"):
            if draw(st.booleans()):
                budgets[field] = draw(_SMALL_AMOUNT_STR)
        if draw(st.booleans()):
            budgets["rolling"] = {
                "windowSeconds": draw(st.integers(min_value=60, max_value=7200)),
                "cap": draw(_SMALL_AMOUNT_STR),
            }
        if draw(st.booleans()):
            budgets["timezone"] = draw(_TIMEZONES)
        if draw(st.booleans()):
            budgets["weekStartsOn"] = draw(st.sampled_from(["monday", "sunday"]))
        if budgets:
            policy["budgets"] = budgets

    if draw(st.booleans()):
        svc_entry: dict[str, Any] = {}
        if draw(st.booleans()):
            svc_entry["cap"] = draw(_SMALL_AMOUNT_STR)
        if draw(st.booleans()):
            svc_entry["dailyCap"] = draw(_SMALL_AMOUNT_STR)
        if draw(st.booleans()):
            svc_entry["window"] = {
                "windowSeconds": draw(st.integers(min_value=60, max_value=3600)),
                "cap": draw(_SMALL_AMOUNT_STR),
            }
        if svc_entry:
            policy["perService"] = {draw(_PAYEES): svc_entry}

    if draw(st.booleans()):
        res_entry: dict[str, Any] = {}
        if draw(st.booleans()):
            res_entry["cap"] = draw(_SMALL_AMOUNT_STR)
        if draw(st.booleans()):
            res_entry["dailyCap"] = draw(_SMALL_AMOUNT_STR)
        if draw(st.booleans()):
            res_entry["match"] = draw(st.sampled_from(["exact", "prefix"]))
        if res_entry:
            res_key = draw(st.sampled_from(["/api/", "/api/quotes", "/api/search"]))
            policy["perResource"] = {res_key: res_entry}

    if draw(st.booleans()):
        policy["perModel"] = {draw(_MODELS): {"enabled": draw(st.booleans())}}

    if draw(st.booleans()):
        rl: dict[str, Any] = {
            "count": draw(st.sampled_from(["settlements", "attempts"])),
            "scope": draw(st.sampled_from(["global", "per-counterparty"])),
        }
        if draw(st.booleans()):
            rl["requestsPerMinute"] = draw(st.integers(min_value=0, max_value=5))
        else:
            rl["windows"] = [
                {
                    "windowSeconds": draw(st.integers(min_value=10, max_value=300)),
                    "limit": draw(st.integers(min_value=0, max_value=5)),
                }
            ]
        policy["rateLimit"] = rl

    if draw(st.booleans()):
        policy["anomaly"] = {"maxSpendPerMinute": draw(_SMALL_AMOUNT_STR)}

    return policy


@st.composite
def valid_payment_intents(draw: st.DrawFn) -> dict[str, Any]:
    """Schema-valid PaymentIntent dicts."""
    return {
        "payee": draw(_PAYEES),
        "resource": draw(_RESOURCES),
        "amount": draw(_SMALL_AMOUNT_STR),
        "asset": draw(_ASSETS),
        "model": draw(_MODELS),
    }


@st.composite
def valid_spend_histories(draw: st.DrawFn) -> tuple[list[dict[str, Any]], str]:
    """Ordered payment/attempt history events plus an evaluation ISO timestamp."""
    start_dt = _BASE_EPOCH + timedelta(
        hours=draw(st.integers(min_value=0, max_value=24 * 60))
    )
    count = draw(st.integers(min_value=0, max_value=6))
    events: list[dict[str, Any]] = []
    cursor = start_dt
    for _ in range(count):
        cursor = cursor + timedelta(
            seconds=draw(st.integers(min_value=0, max_value=3600))
        )
        events.append(
            {
                "kind": draw(st.sampled_from(["payment", "attempt"])),
                "at": _fmt_iso(cursor),
                "intent": draw(valid_payment_intents()),
            }
        )
    now_dt = cursor + timedelta(seconds=draw(st.integers(min_value=0, max_value=7200)))
    return events, _fmt_iso(now_dt)


# ---------------------------------------------------------------------------
# Separate invalid-input strategies
# ---------------------------------------------------------------------------


@st.composite
def invalid_receipt_bodies(draw: st.DrawFn) -> dict[str, Any]:
    """Deliberately schema-invalid receipt bodies for negative differential tests."""
    base = draw(valid_receipt_bodies())
    mutation = draw(
        st.sampled_from(
            [
                "bad-version",
                "negative-amount",
                "float-amount",
                "unknown-field",
                "wrong-settlement-kind",
                "bad-expiry-order",
                "missing-payer",
            ]
        )
    )
    if mutation == "bad-version":
        base["version"] = draw(st.sampled_from([0, 3, "1", True]))
    elif mutation == "negative-amount":
        base["amount"] = "-100"
    elif mutation == "float-amount":
        base["amount"] = "12.34"
    elif mutation == "unknown-field":
        base["unexpectedExtra"] = "nope"
    elif mutation == "wrong-settlement-kind":
        if base["model"] == "mpp-channel":
            base["settlement"] = {"kind": "transaction", "txHash": "a" * 64}
        else:
            base["settlement"] = {
                "kind": "channel-commitment",
                "channelId": "ch-1",
                "sequence": 0,
            }
    elif mutation == "bad-expiry-order":
        base["version"] = 2
        base["offerHash"] = draw(_B64URL_43)
        base["method"] = "GET"
        base["expiresAt"] = base["issuedAt"]
    elif mutation == "missing-payer":
        del base["payer"]
    return base


@st.composite
def invalid_policies(draw: st.DrawFn) -> dict[str, Any]:
    """Deliberately schema-invalid policies for negative differential tests."""
    mutation = draw(
        st.sampled_from(
            [
                "unknown-top-key",
                "bad-version",
                "float-budget",
                "bad-timezone",
                "both-rate-limit-forms",
                "unknown-per-model-cap",
                "smoothing-gt-one",
            ]
        )
    )
    if mutation == "unknown-top-key":
        return {"policyVersion": 1, "unknownKey": True}
    if mutation == "bad-version":
        return {"policyVersion": draw(st.sampled_from([2, 99, -1, True]))}
    if mutation == "float-budget":
        return {"policyVersion": 1, "budgets": {"daily": "10.5"}}
    if mutation == "bad-timezone":
        return {
            "policyVersion": 1,
            "budgets": {"daily": "100", "timezone": "Mars/Olympus"},
        }
    if mutation == "both-rate-limit-forms":
        return {
            "policyVersion": 1,
            "rateLimit": {
                "requestsPerMinute": 5,
                "windows": [{"windowSeconds": 60, "limit": 5}],
            },
        }
    if mutation == "unknown-per-model-cap":
        return {"policyVersion": 1, "perModel": {"x402": {"cap": "100"}}}
    return {
        "policyVersion": 1,
        "anomaly": {
            "adaptive": {
                "kind": "ewma",
                "smoothing": {"numerator": "3", "denominator": "2"},
                "sensitivity": {"numerator": "2", "denominator": "1"},
                "warmupPeriods": 2,
            }
        },
    }
