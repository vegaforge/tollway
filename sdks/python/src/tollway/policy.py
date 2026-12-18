"""Tollway policy engine for Python.

Ports packages/core/src/{policy,policy-schema,policy-trace,budget-period,
rolling-sum,rate-limit,quarantine}.ts using integer base units (`int`, never
`float`), IANA calendar periods via stdlib `zoneinfo`, conservative bucketed
rolling windows, exact sliding-log rate limits, EWMA adaptive anomaly detection,
and concurrency-safe budget reservations.
"""

from __future__ import annotations

import copy
import re
from collections.abc import Callable
from dataclasses import dataclass
from datetime import UTC, date, datetime, timedelta
from typing import Any, Literal, TypeGuard
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from .errors import TollwayError
from .types import SETTLEMENT_MODELS

POLICY_VERSION = 1
POLICY_TRACE_VERSION = 1
DEFAULT_PER_COUNTERPARTY_KEY_LIMIT = 1024
DEFAULT_RESERVATION_TTL_MS = 300_000
WINDOW_MS = 60_000
FIXED_SCALE = 1_000_000

PolicyMode = Literal["enforce", "dry-run"]
PolicyOutcome = Literal["pass", "fail", "not-applicable"]
WeekStartsOn = Literal["monday", "sunday"]
RateLimitCount = Literal["settlements", "attempts"]
RateLimitScope = Literal["global", "per-counterparty"]

_INT_STR = re.compile(r"[0-9]+")
_POS_INT_STR = re.compile(r"[1-9][0-9]*")


def _trunc_div(a: int, b: int) -> int:
    """Integer division truncating toward zero, matching JS BigInt division."""
    q = abs(a) // abs(b)
    return -q if (a < 0) ^ (b < 0) else q


def _is_int(value: Any) -> TypeGuard[int]:
    return isinstance(value, int) and not isinstance(value, bool)


def _is_amount_str(value: Any) -> TypeGuard[str]:
    return isinstance(value, str) and bool(_INT_STR.fullmatch(value))


def _is_pos_amount_str(value: Any) -> TypeGuard[str]:
    return isinstance(value, str) and bool(_POS_INT_STR.fullmatch(value))


def _parse_amount(value: str) -> int:
    if not _is_amount_str(value):
        raise TollwayError("invalid-amount", f"invalid amount: {value}")
    return int(value)


def _iso_from_ms(ms: int) -> str:
    dt = datetime.fromtimestamp(ms / 1000, tz=UTC)
    return dt.strftime("%Y-%m-%dT%H:%M:%S.") + f"{dt.microsecond // 1000:03d}Z"


def _utc_date_str(ms: int) -> str:
    return datetime.fromtimestamp(ms / 1000, tz=UTC).strftime("%Y-%m-%d")


def is_valid_timezone(tz_name: str) -> bool:
    """Return True when ``tz_name`` is a valid IANA time zone."""
    if not isinstance(tz_name, str) or not tz_name.strip():
        return False
    try:
        ZoneInfo(tz_name)
        return True
    except (ZoneInfoNotFoundError, ValueError, KeyError):
        return False


def _local_date(timestamp_ms: int, tz_name: str) -> date:
    dt = datetime.fromtimestamp(timestamp_ms / 1000, tz=ZoneInfo(tz_name))
    return dt.date()


def calendar_period_id(
    kind: Literal["day", "week", "month"],
    timestamp_ms: int,
    timezone: str = "UTC",
    week_starts_on: WeekStartsOn = "monday",
) -> str:
    """Return the sortable calendar period id containing ``timestamp_ms``."""
    local = _local_date(timestamp_ms, timezone)
    if kind == "day":
        return f"day:{local.isoformat()}@{timezone}"
    if kind == "month":
        return f"month:{local.year:04d}-{local.month:02d}@{timezone}"
    # Python weekday(): Monday=0 .. Sunday=6.
    offset = (
        local.weekday() if week_starts_on == "monday" else (local.weekday() + 1) % 7
    )
    week_start = local - timedelta(days=offset)
    return f"week:{week_start.isoformat()}@{timezone}"


def period_date(period_id: str) -> str:
    """Extract the date component from a period id (e.g. ``2026-11-18``)."""
    start = period_id.index(":") + 1
    end = period_id.index("@", start)
    return period_id[start:end]


class PeriodSpendLedger:
    """Monotonic calendar-period spend ledger matching TS ``PeriodSpendLedger``."""

    def __init__(self, period_of: Callable[[int], str]) -> None:
        self._period_of = period_of
        self._current: str | None = None
        self._spend: dict[str, int] = {}

    def period(self, timestamp_ms: int) -> str:
        computed = self._period_of(timestamp_ms)
        if self._current is None or computed > self._current:
            self._current = computed
            prefix = f"{computed}|"
            for key in list(self._spend):
                if not key.startswith(prefix):
                    del self._spend[key]
        return self._current

    def spent(self, timestamp_ms: int, asset: str) -> int:
        return self._spend.get(f"{self.period(timestamp_ms)}|{asset}", 0)

    def add(self, timestamp_ms: int, asset: str, amount: int) -> None:
        key = f"{self.period(timestamp_ms)}|{asset}"
        self._spend[key] = self._spend.get(key, 0) + amount

    def add_in_period(self, pid: str, asset: str, amount: int) -> None:
        if pid != self._current:
            return
        key = f"{pid}|{asset}"
        self._spend[key] = self._spend.get(key, 0) + amount


class RollingSum:
    """Conservative bucketed sliding-window accumulator matching TS ``RollingSum``."""

    def __init__(self, window_ms: int, bucket_ms: int | None = None) -> None:
        if window_ms <= 0:
            raise ValueError(f"window_ms must be positive, got {window_ms}")
        resolved_bucket = (
            bucket_ms if bucket_ms is not None else max(1, window_ms // 60)
        )
        if resolved_bucket <= 0 or resolved_bucket > window_ms:
            raise ValueError(f"invalid bucket_ms {resolved_bucket}")
        self.window_ms = window_ms
        self.bucket_ms = resolved_bucket
        self._buckets: dict[int, int] = {}

    def _bucket_index(self, timestamp_ms: int) -> int:
        return timestamp_ms // self.bucket_ms

    def add(self, now_ms: int, amount: int) -> None:
        self.prune(now_ms)
        idx = self._bucket_index(now_ms)
        self._buckets[idx] = self._buckets.get(idx, 0) + amount

    def sum(self, now_ms: int) -> int:
        cutoff = self._bucket_index(now_ms - self.window_ms)
        return sum(val for idx, val in self._buckets.items() if idx >= cutoff)

    def prune(self, now_ms: int) -> bool:
        cutoff = self._bucket_index(now_ms - self.window_ms)
        for idx in list(self._buckets):
            if idx < cutoff:
                del self._buckets[idx]
        return len(self._buckets) == 0


# ---------------------------------------------------------------------------
# Policy validation (matches packages/core/src/policy-schema.ts)
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class PolicyIssue:
    """One policy schema validation problem with its path."""

    path: tuple[str, ...]
    message: str


class PolicyValidationError(TollwayError):
    """Raised when a policy document fails strict validation."""

    def __init__(self, issues: list[PolicyIssue]) -> None:
        self.issues = list(issues)
        lines = [
            f"{'.'.join(i.path) if i.path else '(root)'}: {i.message}" for i in issues
        ]
        super().__init__("invalid-policy", "invalid policy:\n" + "\n".join(lines))


def _check_unknown_keys(
    obj: dict[str, Any],
    allowed: set[str],
    path: tuple[str, ...],
    issues: list[PolicyIssue],
) -> None:
    for key in obj:
        if key not in allowed:
            issues.append(PolicyIssue((*path, key), "unrecognized key"))


def _validate_window_cap(
    val: Any, path: tuple[str, ...], issues: list[PolicyIssue]
) -> None:
    if not isinstance(val, dict):
        issues.append(PolicyIssue(path, "expected object"))
        return
    _check_unknown_keys(val, {"windowSeconds", "cap"}, path, issues)
    ws = val.get("windowSeconds")
    if not _is_int(ws) or ws < 1:
        issues.append(PolicyIssue((*path, "windowSeconds"), "expected integer >= 1"))
    cap = val.get("cap")
    if not _is_amount_str(cap):
        issues.append(PolicyIssue((*path, "cap"), "expected integer string"))


def _validate_warning_thresholds(
    val: Any, path: tuple[str, ...], issues: list[PolicyIssue]
) -> None:
    if not isinstance(val, list) or len(val) < 1:
        issues.append(PolicyIssue(path, "expected non-empty array of basis points"))
        return
    seen: set[int] = set()
    for idx, item in enumerate(val):
        if not _is_int(item) or item < 1 or item > 10000:
            issues.append(PolicyIssue((*path, str(idx)), "expected integer 1..10000"))
        elif item in seen:
            issues.append(PolicyIssue(path, "warning thresholds must be unique"))
        else:
            seen.add(item)


def _validate_rational(
    val: Any, path: tuple[str, ...], issues: list[PolicyIssue]
) -> tuple[int, int] | None:
    if not isinstance(val, dict):
        issues.append(PolicyIssue(path, "expected object"))
        return None
    _check_unknown_keys(val, {"numerator", "denominator"}, path, issues)
    num = val.get("numerator")
    den = val.get("denominator")
    if _is_pos_amount_str(num) and _is_pos_amount_str(den):
        return (int(num), int(den))
    if not _is_pos_amount_str(num):
        issues.append(
            PolicyIssue((*path, "numerator"), "expected positive integer string")
        )
    if not _is_pos_amount_str(den):
        issues.append(
            PolicyIssue((*path, "denominator"), "expected positive integer string")
        )
    return None


def parse_policy_document(raw: Any) -> dict[str, Any]:
    """Migrate and strictly validate a Tollway policy document.

    Raises ``PolicyValidationError`` (code ``invalid-policy``) on any schema
    violation, unknown key, invalid timezone, or unsupported version.
    """
    if not isinstance(raw, dict):
        raise PolicyValidationError([PolicyIssue((), "expected object")])

    doc = copy.deepcopy(raw)
    if "policyVersion" not in doc:
        doc["policyVersion"] = POLICY_VERSION
    else:
        ver = doc["policyVersion"]
        if ver == 0 and not isinstance(ver, bool):
            doc["policyVersion"] = POLICY_VERSION
        elif ver != POLICY_VERSION or isinstance(ver, bool):
            raise PolicyValidationError(
                [
                    PolicyIssue(
                        ("policyVersion",),
                        f"unsupported policy version {ver!r}; supported versions are "
                        f"0 (legacy) and {POLICY_VERSION}",
                    )
                ]
            )

    issues: list[PolicyIssue] = []
    top_allowed = {
        "$schema",
        "policyVersion",
        "mode",
        "budgets",
        "perService",
        "perResource",
        "perModel",
        "rateLimit",
        "anomaly",
    }
    _check_unknown_keys(doc, top_allowed, (), issues)

    if "$schema" in doc and not isinstance(doc["$schema"], str):
        issues.append(PolicyIssue(("$schema",), "expected string"))
    if "mode" in doc and doc["mode"] not in ("enforce", "dry-run"):
        issues.append(PolicyIssue(("mode",), "expected 'enforce' or 'dry-run'"))

    if "budgets" in doc:
        b = doc["budgets"]
        if not isinstance(b, dict):
            issues.append(PolicyIssue(("budgets",), "expected object"))
        else:
            _check_unknown_keys(
                b,
                {
                    "daily",
                    "weekly",
                    "monthly",
                    "rolling",
                    "warningThresholdsBps",
                    "timezone",
                    "weekStartsOn",
                    "total",
                },
                ("budgets",),
                issues,
            )
            for key in ("daily", "weekly", "monthly", "total"):
                if key in b and not _is_amount_str(b[key]):
                    issues.append(
                        PolicyIssue(("budgets", key), "expected integer string")
                    )
            if "rolling" in b:
                _validate_window_cap(b["rolling"], ("budgets", "rolling"), issues)
            if "warningThresholdsBps" in b:
                _validate_warning_thresholds(
                    b["warningThresholdsBps"],
                    ("budgets", "warningThresholdsBps"),
                    issues,
                )
            if "timezone" in b and not is_valid_timezone(b["timezone"]):
                issues.append(
                    PolicyIssue(("budgets", "timezone"), "expected valid IANA timezone")
                )
            if "weekStartsOn" in b and b["weekStartsOn"] not in ("monday", "sunday"):
                issues.append(
                    PolicyIssue(
                        ("budgets", "weekStartsOn"), "expected 'monday' or 'sunday'"
                    )
                )

    if "perService" in doc:
        ps = doc["perService"]
        if not isinstance(ps, dict):
            issues.append(PolicyIssue(("perService",), "expected object"))
        else:
            for payee, entry in ps.items():
                if not isinstance(payee, str) or not payee:
                    issues.append(
                        PolicyIssue(("perService", str(payee)), "key must be non-empty")
                    )
                    continue
                if not isinstance(entry, dict):
                    issues.append(PolicyIssue(("perService", payee), "expected object"))
                    continue
                _check_unknown_keys(
                    entry,
                    {"cap", "dailyCap", "window", "warningThresholdsBps"},
                    ("perService", payee),
                    issues,
                )
                for key in ("cap", "dailyCap"):
                    if key in entry and not _is_amount_str(entry[key]):
                        issues.append(
                            PolicyIssue(
                                ("perService", payee, key), "expected integer string"
                            )
                        )
                if "window" in entry:
                    _validate_window_cap(
                        entry["window"], ("perService", payee, "window"), issues
                    )
                if "warningThresholdsBps" in entry:
                    _validate_warning_thresholds(
                        entry["warningThresholdsBps"],
                        ("perService", payee, "warningThresholdsBps"),
                        issues,
                    )

    if "perResource" in doc:
        pr = doc["perResource"]
        if not isinstance(pr, dict):
            issues.append(PolicyIssue(("perResource",), "expected object"))
        else:
            for res, entry in pr.items():
                if not isinstance(res, str) or not res:
                    issues.append(
                        PolicyIssue(("perResource", str(res)), "key must be non-empty")
                    )
                    continue
                if not isinstance(entry, dict):
                    issues.append(PolicyIssue(("perResource", res), "expected object"))
                    continue
                _check_unknown_keys(
                    entry,
                    {"cap", "dailyCap", "window", "match"},
                    ("perResource", res),
                    issues,
                )
                for key in ("cap", "dailyCap"):
                    if key in entry and not _is_amount_str(entry[key]):
                        issues.append(
                            PolicyIssue(
                                ("perResource", res, key), "expected integer string"
                            )
                        )
                if "window" in entry:
                    _validate_window_cap(
                        entry["window"], ("perResource", res, "window"), issues
                    )
                if "match" in entry and entry["match"] not in ("exact", "prefix"):
                    issues.append(
                        PolicyIssue(
                            ("perResource", res, "match"),
                            "expected 'exact' or 'prefix'",
                        )
                    )

    if "perModel" in doc:
        pm = doc["perModel"]
        if not isinstance(pm, dict):
            issues.append(PolicyIssue(("perModel",), "expected object"))
        else:
            for model, entry in pm.items():
                if model not in SETTLEMENT_MODELS:
                    issues.append(
                        PolicyIssue(("perModel", str(model)), "unrecognized model")
                    )
                    continue
                if not isinstance(entry, dict):
                    issues.append(PolicyIssue(("perModel", model), "expected object"))
                    continue
                _check_unknown_keys(
                    entry, {"enabled", "minChannelDeposit"}, ("perModel", model), issues
                )
                if "enabled" in entry and not isinstance(entry["enabled"], bool):
                    issues.append(
                        PolicyIssue(("perModel", model, "enabled"), "expected boolean")
                    )
                if "minChannelDeposit" in entry and not _is_amount_str(
                    entry["minChannelDeposit"]
                ):
                    issues.append(
                        PolicyIssue(
                            ("perModel", model, "minChannelDeposit"),
                            "expected integer string",
                        )
                    )

    if "rateLimit" in doc:
        rl = doc["rateLimit"]
        if not isinstance(rl, dict):
            issues.append(PolicyIssue(("rateLimit",), "expected object"))
        else:
            _check_unknown_keys(
                rl,
                {
                    "requestsPerMinute",
                    "windows",
                    "count",
                    "scope",
                    "perCounterpartyKeyLimit",
                },
                ("rateLimit",),
                issues,
            )
            if "requestsPerMinute" in rl and "windows" in rl:
                issues.append(
                    PolicyIssue(
                        ("rateLimit", "windows"),
                        "set either requestsPerMinute or windows, not both",
                    )
                )
            if "requestsPerMinute" in rl and (
                not _is_int(rl["requestsPerMinute"]) or rl["requestsPerMinute"] < 0
            ):
                issues.append(
                    PolicyIssue(
                        ("rateLimit", "requestsPerMinute"),
                        "expected non-negative integer",
                    )
                )
            if "windows" in rl:
                wins = rl["windows"]
                if not isinstance(wins, list) or len(wins) < 1:
                    issues.append(
                        PolicyIssue(
                            ("rateLimit", "windows"), "expected non-empty array"
                        )
                    )
                else:
                    for idx, w in enumerate(wins):
                        if not isinstance(w, dict):
                            issues.append(
                                PolicyIssue(
                                    ("rateLimit", "windows", str(idx)),
                                    "expected object",
                                )
                            )
                            continue
                        _check_unknown_keys(
                            w,
                            {"windowSeconds", "limit"},
                            ("rateLimit", "windows", str(idx)),
                            issues,
                        )
                        if (
                            not _is_int(w.get("windowSeconds"))
                            or w["windowSeconds"] < 1
                        ):
                            issues.append(
                                PolicyIssue(
                                    ("rateLimit", "windows", str(idx), "windowSeconds"),
                                    "expected integer >= 1",
                                )
                            )
                        if not _is_int(w.get("limit")) or w["limit"] < 0:
                            issues.append(
                                PolicyIssue(
                                    ("rateLimit", "windows", str(idx), "limit"),
                                    "expected non-negative integer",
                                )
                            )
            if "count" in rl and rl["count"] not in ("settlements", "attempts"):
                issues.append(
                    PolicyIssue(
                        ("rateLimit", "count"),
                        "expected 'settlements' or 'attempts'",
                    )
                )
            if "scope" in rl and rl["scope"] not in ("global", "per-counterparty"):
                issues.append(
                    PolicyIssue(
                        ("rateLimit", "scope"),
                        "expected 'global' or 'per-counterparty'",
                    )
                )
            if "perCounterpartyKeyLimit" in rl and (
                not _is_int(rl["perCounterpartyKeyLimit"])
                or rl["perCounterpartyKeyLimit"] < 1
            ):
                issues.append(
                    PolicyIssue(
                        ("rateLimit", "perCounterpartyKeyLimit"),
                        "expected integer >= 1",
                    )
                )

    if "anomaly" in doc:
        an = doc["anomaly"]
        if not isinstance(an, dict):
            issues.append(PolicyIssue(("anomaly",), "expected object"))
        else:
            _check_unknown_keys(
                an, {"maxSpendPerMinute", "adaptive"}, ("anomaly",), issues
            )
            if "maxSpendPerMinute" in an and not _is_amount_str(
                an["maxSpendPerMinute"]
            ):
                issues.append(
                    PolicyIssue(
                        ("anomaly", "maxSpendPerMinute"), "expected integer string"
                    )
                )
            if "adaptive" in an:
                ad = an["adaptive"]
                if not isinstance(ad, dict):
                    issues.append(
                        PolicyIssue(("anomaly", "adaptive"), "expected object")
                    )
                else:
                    _check_unknown_keys(
                        ad,
                        {
                            "kind",
                            "smoothing",
                            "sensitivity",
                            "warmupPeriods",
                            "scope",
                            "maxBaselineGrowthPerMinute",
                        },
                        ("anomaly", "adaptive"),
                        issues,
                    )
                    if ad.get("kind") != "ewma":
                        issues.append(
                            PolicyIssue(
                                ("anomaly", "adaptive", "kind"), "expected 'ewma'"
                            )
                        )
                    sm = _validate_rational(
                        ad.get("smoothing"),
                        ("anomaly", "adaptive", "smoothing"),
                        issues,
                    )
                    if sm is not None and sm[0] > sm[1]:
                        issues.append(
                            PolicyIssue(
                                ("anomaly", "adaptive", "smoothing"),
                                "smoothing must be no greater than one",
                            )
                        )
                    _validate_rational(
                        ad.get("sensitivity"),
                        ("anomaly", "adaptive", "sensitivity"),
                        issues,
                    )
                    if not _is_int(ad.get("warmupPeriods")) or ad["warmupPeriods"] < 1:
                        issues.append(
                            PolicyIssue(
                                ("anomaly", "adaptive", "warmupPeriods"),
                                "expected positive integer",
                            )
                        )
                    if "scope" in ad and ad["scope"] not in ("asset", "asset-payee"):
                        issues.append(
                            PolicyIssue(
                                ("anomaly", "adaptive", "scope"),
                                "expected 'asset' or 'asset-payee'",
                            )
                        )
                    if "maxBaselineGrowthPerMinute" in ad and not _is_amount_str(
                        ad["maxBaselineGrowthPerMinute"]
                    ):
                        issues.append(
                            PolicyIssue(
                                ("anomaly", "adaptive", "maxBaselineGrowthPerMinute"),
                                "expected integer string",
                            )
                        )

    if issues:
        raise PolicyValidationError(issues)
    return doc


# ---------------------------------------------------------------------------
# Quarantine
# ---------------------------------------------------------------------------


@dataclass
class QuarantineEntry:
    """One quarantine record for a counterparty."""

    counterparty: str
    reason: str
    drift: dict[str, Any]
    quarantined_at: str
    released_by: str | None = None
    released_at: str | None = None

    def to_dict(self) -> dict[str, Any]:
        out: dict[str, Any] = {
            "counterparty": self.counterparty,
            "reason": self.reason,
            "drift": dict(self.drift),
            "quarantinedAt": self.quarantined_at,
        }
        if self.released_by is not None:
            out["releasedBy"] = self.released_by
        if self.released_at is not None:
            out["releasedAt"] = self.released_at
        return out


class MemoryQuarantine:
    """In-memory counterparty quarantine with audited release."""

    def __init__(
        self,
        *,
        auto_release_after_ms: int | None = None,
        now: Callable[[], str] | None = None,
    ) -> None:
        if auto_release_after_ms is not None and auto_release_after_ms <= 0:
            raise TollwayError(
                "invalid-policy", "auto_release_after_ms must be positive"
            )
        self._auto_release_after_ms = auto_release_after_ms
        self._now = now or (
            lambda: _iso_from_ms(int(datetime.now(UTC).timestamp() * 1000))
        )
        self._active: dict[str, QuarantineEntry] = {}
        self._log: list[QuarantineEntry] = []

    def _maybe_expire(self, counterparty: str) -> QuarantineEntry | None:
        entry = self._active.get(counterparty)
        if entry is None:
            return None
        if self._auto_release_after_ms is not None:
            q_ms = int(
                round(
                    datetime.fromisoformat(
                        entry.quarantined_at.replace("Z", "+00:00")
                    ).timestamp()
                    * 1000
                )
            )
            cur_iso = self._now()
            cur_ms = int(
                round(
                    datetime.fromisoformat(cur_iso.replace("Z", "+00:00")).timestamp()
                    * 1000
                )
            )
            if cur_ms - q_ms >= self._auto_release_after_ms:
                entry.released_by = "auto-expiry"
                entry.released_at = cur_iso
                del self._active[counterparty]
                return None
        return entry

    def quarantine(
        self, counterparty: str, reason: str, drift: dict[str, Any]
    ) -> QuarantineEntry:
        if not counterparty.strip():
            raise TollwayError(
                "invalid-policy", "quarantine counterparty must not be empty"
            )
        existing = self._maybe_expire(counterparty)
        if existing is not None:
            return existing
        entry = QuarantineEntry(
            counterparty=counterparty,
            reason=reason,
            drift=dict(drift),
            quarantined_at=self._now(),
        )
        self._active[counterparty] = entry
        self._log.append(entry)
        return entry

    def release(self, counterparty: str, released_by: str) -> QuarantineEntry | None:
        if not released_by.strip():
            raise TollwayError(
                "invalid-policy", "release requires a non-empty releasedBy"
            )
        entry = self._maybe_expire(counterparty)
        if entry is None:
            return None
        entry.released_by = released_by
        entry.released_at = self._now()
        del self._active[counterparty]
        return entry

    def lookup(self, counterparty: str) -> QuarantineEntry | None:
        return self._maybe_expire(counterparty)

    def history(self, counterparty: str | None = None) -> list[QuarantineEntry]:
        if counterparty is not None:
            self._maybe_expire(counterparty)
            return [e for e in self._log if e.counterparty == counterparty]
        for key in list(self._active):
            self._maybe_expire(key)
        return list(self._log)


# ---------------------------------------------------------------------------
# Rate limiter
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class _RateWindow:
    window_seconds: int
    window_ms: int
    limit: int


class _RateLimiter:
    def __init__(self, config: dict[str, Any]) -> None:
        raw_windows = config.get("windows")
        if raw_windows is not None:
            self._windows = [
                _RateWindow(
                    window_seconds=w["windowSeconds"],
                    window_ms=w["windowSeconds"] * 1000,
                    limit=w["limit"],
                )
                for w in raw_windows
            ]
        elif "requestsPerMinute" in config:
            self._windows = [
                _RateWindow(
                    window_seconds=60,
                    window_ms=60_000,
                    limit=config["requestsPerMinute"],
                )
            ]
        else:
            self._windows = []

        self.count: RateLimitCount = config.get("count", "settlements")
        self._scope: RateLimitScope = config.get("scope", "global")
        self._key_limit: int = config.get(
            "perCounterpartyKeyLimit", DEFAULT_PER_COUNTERPARTY_KEY_LIMIT
        )
        self._longest_ms = max((w.window_ms for w in self._windows), default=0)
        self._max_log_length = max((w.limit for w in self._windows), default=0)
        self._logs: dict[str, list[int]] = {}

    @property
    def enabled(self) -> bool:
        return len(self._windows) > 0

    def _key_for(self, payee: str) -> str:
        return "" if self._scope == "global" else payee

    def _is_active(self, log: list[int], now: int) -> bool:
        return bool(log) and (now - log[-1] <= self._longest_ms)

    def _count_in(self, log: list[int], win: _RateWindow, now: int) -> int:
        total = 0
        for ts in reversed(log):
            if now - ts > win.window_ms:
                break
            total += 1
        return total

    def _active_keys(self, now: int) -> int:
        return sum(1 for log in self._logs.values() if self._is_active(log, now))

    def evaluate(self, payee: str, now: int) -> dict[str, Any]:
        key = self._key_for(payee)
        where = (
            f"per-counterparty rate limit for {payee}"
            if self._scope == "per-counterparty"
            else "global rate limit"
        )
        log = self._logs.get(key, [])

        if (
            self._scope == "per-counterparty"
            and key not in self._logs
            and self._active_keys(now) >= self._key_limit
        ):
            first = self._windows[0]
            return {
                "id": "rate-limit",
                "rule": "rate-limit",
                "configured": True,
                "outcome": "fail",
                "limit": str(first.limit),
                "current": "0",
                "projected": "1",
                "window": {"kind": "sliding", "seconds": first.window_seconds},
                "detail": (
                    f"{where}: already tracking {self._key_limit} active "
                    "counterparties, the most perCounterpartyKeyLimit allows; "
                    "a new counterparty waits until one goes idle"
                ),
            }

        reported: _RateWindow | None = None
        reported_count = 0
        failed = False
        for win in self._windows:
            in_win = self._count_in(log, win, now)
            full = in_win + 1 > win.limit
            if full and not failed:
                reported = win
                reported_count = in_win
                failed = True
            elif not failed and (
                reported is None
                or (win.limit - in_win) < (reported.limit - reported_count)
            ):
                reported = win
                reported_count = in_win

        assert reported is not None
        projected = reported_count + 1
        what = "attempts" if self.count == "attempts" else "settled payments"
        return {
            "id": "rate-limit",
            "rule": "rate-limit",
            "configured": True,
            "outcome": "fail" if failed else "pass",
            "limit": str(reported.limit),
            "current": str(reported_count),
            "projected": str(projected),
            "window": {"kind": "sliding", "seconds": reported.window_seconds},
            "detail": (
                f"{where} exceeded: {reported_count} {what} in the last "
                f"{reported.window_seconds} seconds, limit {reported.limit}"
                if failed
                else f"{where}: {projected} of {reported.limit} {what} in the "
                f"last {reported.window_seconds} seconds"
            ),
        }

    def record(self, payee: str, now: int) -> None:
        key = self._key_for(payee)
        log = self._logs.get(key)
        if log is None:
            if self._scope == "per-counterparty" and len(self._logs) >= self._key_limit:
                for cand in list(self._logs):
                    if not self._is_active(self._logs[cand], now):
                        del self._logs[cand]
                if len(self._logs) >= self._key_limit:
                    return
            log = []
            self._logs[key] = log
        log.append(now)
        while log and now - log[0] > self._longest_ms:
            log.pop(0)
        if len(log) > self._max_log_length:
            del log[: len(log) - self._max_log_length]
        if not log:
            self._logs.pop(key, None)


# ---------------------------------------------------------------------------
# Policy engine public types & implementation
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class PaymentIntent:
    """A payment the policy engine is asked to allow or block."""

    payee: str
    resource: str
    amount: str
    asset: str
    model: str = "x402"

    def to_dict(self) -> dict[str, str]:
        return {
            "payee": self.payee,
            "resource": self.resource,
            "amount": self.amount,
            "asset": self.asset,
            "model": self.model,
        }


@dataclass(frozen=True)
class PolicyDecision:
    """Outcome of ``PolicyEngine.decide`` / ``check``."""

    allowed: bool
    rule: str | None = None
    detail: str | None = None

    def to_dict(self) -> dict[str, Any]:
        if self.allowed:
            return {"allowed": True}
        return {"allowed": False, "rule": self.rule, "detail": self.detail}


@dataclass(frozen=True)
class PolicyHeadroom:
    """Spend room left under the tightest ceiling for one asset and payee."""

    asset: str
    payee: str
    headroom: str | None
    limited_by: str | None


@dataclass(frozen=True)
class ChannelOpenDecision:
    """Outcome of ``PolicyEngine.evaluate_channel_open``."""

    allowed: bool
    would_block: bool
    rule: str | None
    detail: str


@dataclass(frozen=True)
class PolicyReservation:
    """Handle for a live budget reservation."""

    id: str
    expires_at: str


@dataclass(frozen=True)
class PolicyReservationAttempt:
    """Result of ``PolicyEngine.reserve``."""

    trace: dict[str, Any]
    reservation: PolicyReservation | None = None


@dataclass
class _AdaptiveState:
    bucket_start: int
    bucket_spend: int = 0
    baseline: int | None = None
    deviation: int = 0
    samples: int = 0


@dataclass
class _ReservationRecord:
    intent: PaymentIntent
    deadline: int
    undo: Callable[[], None]
    state: Literal["held", "committed", "released", "expired"]


def _rule_of(rule_id: str) -> str:
    if rule_id.startswith("budget-"):
        return "budget"
    return rule_id


def _spend_ceiling(
    rule_id: str,
    name: str,
    subject: str,
    limit_value: str | None,
    configured: bool,
    current: int,
    amount: int,
    window: dict[str, Any],
) -> dict[str, Any]:
    rule = _rule_of(rule_id)
    if limit_value is None:
        return {
            "id": rule_id,
            "rule": rule,
            "configured": configured,
            "outcome": "not-applicable",
            "limit": None,
            "current": None,
            "projected": None,
            "window": None,
            "detail": f"policy sets no {name} {subject}",
        }
    limit = _parse_amount(limit_value)
    projected = current + amount
    fails = projected > limit
    return {
        "id": rule_id,
        "rule": rule,
        "configured": configured,
        "outcome": "fail" if fails else "pass",
        "limit": str(limit),
        "current": str(current),
        "projected": str(projected),
        "window": window,
        "detail": (
            f"{name} exceeded {subject}: {projected} > {limit}"
            if fails
            else f"{name} {subject}: {projected} <= {limit}"
        ),
    }


def _match_resource_entries(
    per_resource: dict[str, dict[str, Any]], resource: str
) -> list[tuple[str, dict[str, Any]]]:
    matches: list[tuple[str, dict[str, Any]]] = []
    if resource in per_resource:
        matches.append((resource, per_resource[resource]))
    prefixes = [
        (key, entry)
        for key, entry in per_resource.items()
        if key != resource
        and entry.get("match") == "prefix"
        and resource.startswith(key)
    ]
    prefixes.sort(key=lambda item: len(item[0]), reverse=True)
    return [*matches, *prefixes]


class PolicyEngine:
    """Evaluates spending rules, calendar/rolling budgets, rate limits, and holds."""

    def __init__(
        self,
        policy: dict[str, Any],
        *,
        clock: Callable[[], int] | None = None,
        reservation_ttl_ms: int = DEFAULT_RESERVATION_TTL_MS,
    ) -> None:
        self.policy = parse_policy_document(policy)
        self._clock = clock or (lambda: int(datetime.now(UTC).timestamp() * 1000))
        self.mode: PolicyMode = self.policy.get("mode", "enforce")
        budgets = self.policy.get("budgets") or {}
        tz = budgets.get("timezone", "UTC")
        week_starts: WeekStartsOn = budgets.get("weekStartsOn", "monday")

        initial_now = self._clock()
        self._day = _utc_date_str(initial_now)
        self._daily_budget = PeriodSpendLedger(
            lambda t: calendar_period_id("day", t, tz)
        )
        self._weekly_budget = PeriodSpendLedger(
            lambda t: calendar_period_id("week", t, tz, week_starts)
        )
        self._monthly_budget = PeriodSpendLedger(
            lambda t: calendar_period_id("month", t, tz)
        )
        self._rolling_budget: dict[str, RollingSum] = {}
        self._total_spend: dict[str, int] = {}
        self._service_spend: dict[str, int] = {}
        self._service_daily: dict[str, int] = {}
        self._service_window: dict[str, RollingSum] = {}
        self._resource_spend: dict[str, int] = {}
        self._resource_daily: dict[str, int] = {}
        self._resource_window: dict[str, RollingSum] = {}
        rl_cfg = self.policy.get("rateLimit")
        rl = _RateLimiter(rl_cfg) if isinstance(rl_cfg, dict) else None
        self._rate_limiter: _RateLimiter | None = rl if (rl and rl.enabled) else None
        self._anomaly_samples: list[tuple[int, str, int]] = []
        self._adaptive: dict[str, _AdaptiveState] = {}

        self._reservation_ttl_ms = reservation_ttl_ms
        self._reservation_count = 0
        self._reservations: dict[str, _ReservationRecord] = {}
        self._held_ids: set[str] = set()

    def _reset_daily_if_needed(self, now: int) -> None:
        today = _utc_date_str(now)
        if today != self._day:
            self._service_daily.clear()
            self._resource_daily.clear()
            self._day = today

    def _prune_window(self, now: int) -> None:
        while self._anomaly_samples and self._anomaly_samples[0][2] < now - WINDOW_MS:
            self._anomaly_samples.pop(0)

    def _prune_rolling(self, now: int) -> None:
        for mapping in (
            self._rolling_budget,
            self._service_window,
            self._resource_window,
        ):
            for key in list(mapping):
                if mapping[key].prune(now):
                    del mapping[key]

    def _expire_reservations(self, now: int) -> None:
        for res_id in list(self._held_ids):
            rec = self._reservations.get(res_id)
            if rec is None or rec.deadline > now:
                continue
            self._held_ids.discard(res_id)
            rec.undo()
            rec.state = "expired"

    def _update_adaptive(
        self, state: _AdaptiveState, sample: int, cfg: dict[str, Any]
    ) -> None:
        alpha_num = int(cfg["smoothing"]["numerator"])
        alpha_den = int(cfg["smoothing"]["denominator"])
        growth = (
            int(cfg["maxBaselineGrowthPerMinute"])
            if cfg.get("maxBaselineGrowthPerMinute") is not None
            else None
        )
        sample_fixed = sample * FIXED_SCALE
        if state.baseline is None:
            state.baseline = sample_fixed
            state.deviation = 0
            state.samples = 1
            return
        baseline = state.baseline
        delta = sample_fixed - baseline
        change = _trunc_div(delta * alpha_num, alpha_den)
        if growth is not None and change > growth * FIXED_SCALE:
            change = growth * FIXED_SCALE
        state.baseline = baseline + change
        dev_delta = abs(delta) - state.deviation
        state.deviation += _trunc_div(dev_delta * alpha_num, alpha_den)
        state.samples += 1

    def _roll_adaptive(self, now: int) -> None:
        cfg = (self.policy.get("anomaly") or {}).get("adaptive")
        if cfg is None:
            return
        bucket_start = (now // WINDOW_MS) * WINDOW_MS
        for det in self._adaptive.values():
            while det.bucket_start < bucket_start:
                self._update_adaptive(det, det.bucket_spend, cfg)
                det.bucket_start += WINDOW_MS
                det.bucket_spend = 0

    def _add_to_map(
        self, mapping: dict[str, int], key: str, amount: int
    ) -> Callable[[], None]:
        mapping[key] = mapping.get(key, 0) + amount

        def _undo() -> None:
            mapping[key] = mapping.get(key, 0) - amount

        return _undo

    def _add_to_rolling(
        self, acc: RollingSum, at: int, amount: int
    ) -> Callable[[], None]:
        acc.add(at, amount)

        def _undo() -> None:
            bucket_end = ((at // acc.bucket_ms) + 1) * acc.bucket_ms
            if self._clock() < bucket_end + acc.window_ms:
                acc.add(at, -amount)

        return _undo

    def _apply_record(self, intent: PaymentIntent, now: int) -> Callable[[], None]:
        self._reset_daily_if_needed(now)
        day = self._day
        amount = _parse_amount(intent.amount)
        asset = intent.asset
        undos: list[Callable[[], None]] = []

        for ledger in (self._daily_budget, self._weekly_budget, self._monthly_budget):
            pid = ledger.period(now)
            ledger.add(now, asset, amount)

            def _undo_ledger(_l: PeriodSpendLedger = ledger, _p: str = pid) -> None:
                _l.add_in_period(_p, asset, -amount)

            undos.append(_undo_ledger)

        rolling_cfg = (self.policy.get("budgets") or {}).get("rolling")
        if rolling_cfg is not None:
            acc = self._rolling_budget.get(asset)
            if acc is None:
                acc = RollingSum(rolling_cfg["windowSeconds"] * 1000)
                self._rolling_budget[asset] = acc
            undos.append(self._add_to_rolling(acc, now, amount))

        undos.append(self._add_to_map(self._total_spend, asset, amount))
        svc_key = f"{intent.payee}:{asset}"
        undos.append(self._add_to_map(self._service_spend, svc_key, amount))

        svc_cfg = (self.policy.get("perService") or {}).get(intent.payee) or {}
        if svc_cfg.get("dailyCap") is not None:
            restore = self._add_to_map(self._service_daily, svc_key, amount)

            def _undo_svc_daily(
                _restore: Callable[[], None] = restore, _day: str = day
            ) -> None:
                if self._day == _day:
                    _restore()

            undos.append(_undo_svc_daily)
        if svc_cfg.get("window") is not None:
            acc = self._service_window.get(svc_key)
            if acc is None:
                acc = RollingSum(svc_cfg["window"]["windowSeconds"] * 1000)
                self._service_window[svc_key] = acc
            undos.append(self._add_to_rolling(acc, now, amount))

        per_res = self.policy.get("perResource")
        if per_res:
            for key, entry in _match_resource_entries(per_res, intent.resource):
                r_key = f"{key}:{asset}"
                if entry.get("cap") is not None:
                    undos.append(self._add_to_map(self._resource_spend, r_key, amount))
                if entry.get("dailyCap") is not None:
                    restore_r = self._add_to_map(self._resource_daily, r_key, amount)

                    def _undo_res_daily(
                        _restore: Callable[[], None] = restore_r, _day: str = day
                    ) -> None:
                        if self._day == _day:
                            _restore()

                    undos.append(_undo_res_daily)
                if entry.get("window") is not None:
                    acc = self._resource_window.get(r_key)
                    if acc is None:
                        acc = RollingSum(entry["window"]["windowSeconds"] * 1000)
                        self._resource_window[r_key] = acc
                    undos.append(self._add_to_rolling(acc, now, amount))

        self._roll_adaptive(now)
        ad_cfg = (self.policy.get("anomaly") or {}).get("adaptive")
        if ad_cfg is not None:
            scope = ad_cfg.get("scope", "asset")
            akey = asset if scope == "asset" else f"{asset}:{intent.payee}"
            bstart = (now // WINDOW_MS) * WINDOW_MS
            existing_det = self._adaptive.get(akey)
            if existing_det is None:
                active_det = _AdaptiveState(bucket_start=bstart)
                self._adaptive[akey] = active_det
            else:
                active_det = existing_det
            active_det.bucket_spend += amount

            def _undo_ad(_det: _AdaptiveState = active_det, _bs: int = bstart) -> None:
                if _det.bucket_start == _bs:
                    _det.bucket_spend -= amount

            undos.append(_undo_ad)

        sample = (amount, asset, now)
        self._anomaly_samples.append(sample)

        def _undo_sample() -> None:
            try:
                self._anomaly_samples.remove(sample)
            except ValueError:
                pass

        undos.append(_undo_sample)

        def _undo_all() -> None:
            for step in reversed(undos):
                step()

        return _undo_all

    def evaluate(self, intent: PaymentIntent) -> dict[str, Any]:
        """Evaluate every rule in order and return the full trace dict."""
        now = self._clock()
        self._reset_daily_if_needed(now)
        amount = _parse_amount(intent.amount)
        self._prune_window(now)
        self._prune_rolling(now)
        self._expire_reservations(now)
        self._roll_adaptive(now)

        entries = [
            self._eval_per_model_disabled(intent),
            self._eval_min_channel_deposit(intent),
            self._eval_budget_daily(intent, amount, now),
            self._eval_budget_weekly(intent, amount, now),
            self._eval_budget_monthly(intent, amount, now),
            self._eval_budget_rolling(intent, amount, now),
            self._eval_budget_total(intent, amount),
            self._eval_per_service(intent, amount),
            self._eval_per_service_daily(intent, amount),
            self._eval_per_service_window(intent, amount, now),
            self._eval_per_resource(
                "per-resource", "per-resource cap", intent, amount, now
            ),
            self._eval_per_resource(
                "per-resource-daily", "per-resource daily cap", intent, amount, now
            ),
            self._eval_per_resource(
                "per-resource-window", "per-resource rolling cap", intent, amount, now
            ),
            self._eval_rate_limit(intent, now),
            self._eval_anomaly(intent, amount, now),
            self._eval_adaptive_anomaly(intent, amount),
        ]
        first_fail = next((e for e in entries if e["outcome"] == "fail"), None)
        would_block = first_fail is not None
        return {
            "version": POLICY_TRACE_VERSION,
            "mode": self.mode,
            "evaluatedAt": _iso_from_ms(now),
            "intent": intent.to_dict(),
            "allowed": self.mode == "dry-run" or not would_block,
            "wouldBlock": would_block,
            "blockedBy": first_fail["id"] if first_fail else None,
            "entries": entries,
        }

    def decide(self, intent: PaymentIntent) -> PolicyDecision:
        """Return the ``PolicyDecision`` derived from ``evaluate(intent)``."""
        trace = self.evaluate(intent)
        if trace["allowed"]:
            return PolicyDecision(allowed=True)
        failing = next(e for e in trace["entries"] if e["outcome"] == "fail")
        return PolicyDecision(
            allowed=False, rule=failing["rule"], detail=failing["detail"]
        )

    check = decide

    def record_attempt(self, intent: PaymentIntent) -> None:
        """Count one attempt toward an attempts-based rate limit."""
        if self._rate_limiter and self._rate_limiter.count == "attempts":
            self._rate_limiter.record(intent.payee, self._clock())

    def admit(self, intent: PaymentIntent) -> dict[str, Any]:
        """Evaluate and, if allowed, count one attempt atomically."""
        trace = self.evaluate(intent)
        if trace["allowed"]:
            self.record_attempt(intent)
        return trace

    def record(self, intent: PaymentIntent) -> None:
        """Record a settled payment across all spend ledgers and rate limiters."""
        now = self._clock()
        self._apply_record(intent, now)
        if self._rate_limiter and self._rate_limiter.count == "settlements":
            self._rate_limiter.record(intent.payee, now)
        self._prune_window(now)
        self._prune_rolling(now)

    def reserve(self, intent: PaymentIntent) -> PolicyReservationAttempt:
        """Evaluate, count an attempt, and hold spend until commit or release."""
        trace = self.evaluate(intent)
        if trace["allowed"]:
            self.record_attempt(intent)
        if not trace["allowed"]:
            return PolicyReservationAttempt(trace=trace, reservation=None)
        now = self._clock()
        self._reservation_count += 1
        res_id = f"reservation-{self._reservation_count}"
        deadline = now + self._reservation_ttl_ms
        res = PolicyReservation(id=res_id, expires_at=_iso_from_ms(deadline))
        self._reservations[res_id] = _ReservationRecord(
            intent=intent,
            deadline=deadline,
            undo=self._apply_record(intent, now),
            state="held",
        )
        self._held_ids.add(res_id)
        return PolicyReservationAttempt(trace=trace, reservation=res)

    def commit(self, reservation: PolicyReservation) -> None:
        """Finalize a reserved payment's spend."""
        rec = self._reservations.get(reservation.id)
        if rec is None:
            raise TollwayError(
                "policy-reservation",
                f"policy reservation {reservation.id} was not issued by this engine",
            )
        if rec.state == "committed":
            return
        if rec.state == "released":
            raise TollwayError(
                "policy-reservation",
                f"policy reservation {reservation.id} was released, "
                "so it cannot be committed",
            )
        now = self._clock()
        if rec.state == "held":
            self._held_ids.discard(reservation.id)
        else:
            rec.undo = self._apply_record(rec.intent, now)
        rec.state = "committed"
        if self._rate_limiter and self._rate_limiter.count == "settlements":
            self._rate_limiter.record(rec.intent.payee, now)

    def release(self, reservation: PolicyReservation) -> None:
        """Release an uncommitted reservation and return its held spend."""
        rec = self._reservations.get(reservation.id)
        if rec is None:
            raise TollwayError(
                "policy-reservation",
                f"policy reservation {reservation.id} was not issued by this engine",
            )
        if rec.state == "committed":
            raise TollwayError(
                "policy-reservation",
                f"policy reservation {reservation.id} was committed, "
                "so its spend is final",
            )
        if rec.state != "held":
            return
        self._held_ids.discard(reservation.id)
        rec.undo()
        rec.state = "released"

    def _spend_ceilings(self, payee: str, asset: str) -> list[tuple[str, int, int]]:
        now = self._clock()
        self._reset_daily_if_needed(now)
        budgets = self.policy.get("budgets") or {}
        ceilings: list[tuple[str, int, int]] = []
        if budgets.get("daily") is not None:
            ceilings.append(
                (
                    "budget-daily",
                    int(budgets["daily"]),
                    self._daily_budget.spent(now, asset),
                )
            )
        if budgets.get("weekly") is not None:
            ceilings.append(
                (
                    "budget-weekly",
                    int(budgets["weekly"]),
                    self._weekly_budget.spent(now, asset),
                )
            )
        if budgets.get("monthly") is not None:
            ceilings.append(
                (
                    "budget-monthly",
                    int(budgets["monthly"]),
                    self._monthly_budget.spent(now, asset),
                )
            )
        if budgets.get("rolling") is not None:
            acc = self._rolling_budget.get(asset)
            ceilings.append(
                (
                    "budget-rolling",
                    int(budgets["rolling"]["cap"]),
                    acc.sum(now) if acc else 0,
                )
            )
        if budgets.get("total") is not None:
            ceilings.append(
                ("budget-total", int(budgets["total"]), self._total_spend.get(asset, 0))
            )
        svc = (self.policy.get("perService") or {}).get(payee) or {}
        svc_key = f"{payee}:{asset}"
        if svc.get("cap") is not None:
            ceilings.append(
                ("per-service", int(svc["cap"]), self._service_spend.get(svc_key, 0))
            )
        if svc.get("dailyCap") is not None:
            ceilings.append(
                (
                    "per-service-daily",
                    int(svc["dailyCap"]),
                    self._service_daily.get(svc_key, 0),
                )
            )
        if svc.get("window") is not None:
            acc = self._service_window.get(svc_key)
            ceilings.append(
                (
                    "per-service-window",
                    int(svc["window"]["cap"]),
                    acc.sum(self._clock()) if acc else 0,
                )
            )
        return ceilings

    def headroom(self, asset: str, payee: str) -> PolicyHeadroom:
        """Return remaining room under the tightest ceiling for asset and payee."""
        tightest: tuple[str, int] | None = None
        for rule, limit, spent in self._spend_ceilings(payee, asset):
            left = max(0, limit - spent)
            if tightest is None or left < tightest[1]:
                tightest = (rule, left)
        if tightest is None:
            return PolicyHeadroom(
                asset=asset, payee=payee, headroom=None, limited_by=None
            )
        return PolicyHeadroom(
            asset=asset,
            payee=payee,
            headroom=str(tightest[1]),
            limited_by=tightest[0],
        )

    def evaluate_channel_open(
        self, payee: str, asset: str, deposit: str
    ) -> ChannelOpenDecision:
        """Check whether a channel deposit fits ``minChannelDeposit`` and headroom."""
        dep = _parse_amount(deposit)
        failures: list[tuple[str, str]] = []
        min_dep = ((self.policy.get("perModel") or {}).get("mpp-channel") or {}).get(
            "minChannelDeposit"
        )
        if min_dep is not None and dep < int(min_dep):
            failures.append(
                (
                    "min-channel-deposit",
                    f"deposit {deposit} is below minimum channel deposit {min_dep}",
                )
            )
        for rule, limit, spent in self._spend_ceilings(payee, asset):
            left = max(0, limit - spent)
            if dep > left:
                failures.append(
                    (rule, f"deposit {deposit} exceeds the {rule} headroom of {left}")
                )
        if not failures:
            return ChannelOpenDecision(
                allowed=True,
                would_block=False,
                rule=None,
                detail=f"deposit {deposit} is within policy",
            )
        rule, detail = failures[0]
        return ChannelOpenDecision(
            allowed=self.mode == "dry-run",
            would_block=True,
            rule=rule,
            detail=detail,
        )

    # ---- Individual rule evaluators (matching RULES order in policy.ts) ----

    def _eval_per_model_disabled(self, intent: PaymentIntent) -> dict[str, Any]:
        pm = self.policy.get("perModel") or {}
        configured = any(cfg.get("enabled") is not None for cfg in pm.values())
        enabled = (pm.get(intent.model) or {}).get("enabled")
        if enabled is None:
            return {
                "id": "per-model-disabled",
                "rule": "per-model-disabled",
                "configured": configured,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": (
                    f"policy does not enable or disable settlement model {intent.model}"
                ),
            }
        return {
            "id": "per-model-disabled",
            "rule": "per-model-disabled",
            "configured": configured,
            "outcome": "pass" if enabled else "fail",
            "limit": None,
            "current": None,
            "projected": None,
            "window": None,
            "detail": (
                f"settlement model {intent.model} is enabled by policy"
                if enabled
                else f"settlement model {intent.model} is disabled by policy"
            ),
        }

    def _eval_min_channel_deposit(self, intent: PaymentIntent) -> dict[str, Any]:
        pm = self.policy.get("perModel") or {}
        configured = any(
            cfg.get("minChannelDeposit") is not None for cfg in pm.values()
        )
        return {
            "id": "min-channel-deposit",
            "rule": "min-channel-deposit",
            "configured": configured,
            "outcome": "not-applicable",
            "limit": None,
            "current": None,
            "projected": None,
            "window": None,
            "detail": (
                "minimum channel deposit is checked when a channel opens, "
                "not per payment"
                if intent.model == "mpp-channel"
                else f"minimum channel deposit does not apply to {intent.model}"
            ),
        }

    def _eval_budget_daily(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        budgets = self.policy.get("budgets") or {}
        tz = budgets.get("timezone")
        day = period_date(self._daily_budget.period(now))
        window = (
            {"kind": "calendar-day", "day": day, "timezone": tz}
            if tz is not None
            else {"kind": "utc-day", "day": day}
        )
        return _spend_ceiling(
            "budget-daily",
            "daily budget",
            f"for {intent.asset}",
            budgets.get("daily"),
            budgets.get("daily") is not None,
            self._daily_budget.spent(now, intent.asset),
            amount,
            window,
        )

    def _eval_budget_weekly(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        budgets = self.policy.get("budgets") or {}
        return _spend_ceiling(
            "budget-weekly",
            "weekly budget",
            f"for {intent.asset}",
            budgets.get("weekly"),
            budgets.get("weekly") is not None,
            self._weekly_budget.spent(now, intent.asset),
            amount,
            {
                "kind": "calendar-week",
                "weekStart": period_date(self._weekly_budget.period(now)),
                "timezone": budgets.get("timezone", "UTC"),
            },
        )

    def _eval_budget_monthly(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        budgets = self.policy.get("budgets") or {}
        return _spend_ceiling(
            "budget-monthly",
            "monthly budget",
            f"for {intent.asset}",
            budgets.get("monthly"),
            budgets.get("monthly") is not None,
            self._monthly_budget.spent(now, intent.asset),
            amount,
            {
                "kind": "calendar-month",
                "month": period_date(self._monthly_budget.period(now)),
                "timezone": budgets.get("timezone", "UTC"),
            },
        )

    def _eval_budget_rolling(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        cfg = (self.policy.get("budgets") or {}).get("rolling")
        if cfg is None:
            return {
                "id": "budget-rolling",
                "rule": "budget",
                "configured": False,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": f"policy sets no rolling budget for {intent.asset}",
            }
        acc = self._rolling_budget.get(intent.asset)
        return _spend_ceiling(
            "budget-rolling",
            f"{cfg['windowSeconds']}s rolling budget",
            f"for {intent.asset}",
            cfg["cap"],
            True,
            acc.sum(now) if acc else 0,
            amount,
            {"kind": "sliding", "seconds": cfg["windowSeconds"]},
        )

    def _eval_budget_total(self, intent: PaymentIntent, amount: int) -> dict[str, Any]:
        budgets = self.policy.get("budgets") or {}
        return _spend_ceiling(
            "budget-total",
            "total budget",
            f"for {intent.asset}",
            budgets.get("total"),
            budgets.get("total") is not None,
            self._total_spend.get(intent.asset, 0),
            amount,
            {"kind": "lifetime"},
        )

    def _eval_per_service(self, intent: PaymentIntent, amount: int) -> dict[str, Any]:
        ps = self.policy.get("perService") or {}
        svc = ps.get(intent.payee) or {}
        return _spend_ceiling(
            "per-service",
            "per-service cap",
            f"for {intent.payee}",
            svc.get("cap"),
            any(cfg.get("cap") is not None for cfg in ps.values()),
            self._service_spend.get(f"{intent.payee}:{intent.asset}", 0),
            amount,
            {"kind": "lifetime"},
        )

    def _eval_per_service_daily(
        self, intent: PaymentIntent, amount: int
    ) -> dict[str, Any]:
        ps = self.policy.get("perService") or {}
        svc = ps.get(intent.payee) or {}
        return _spend_ceiling(
            "per-service-daily",
            "per-service daily cap",
            f"for {intent.payee}",
            svc.get("dailyCap"),
            any(cfg.get("dailyCap") is not None for cfg in ps.values()),
            self._service_daily.get(f"{intent.payee}:{intent.asset}", 0),
            amount,
            {"kind": "utc-day", "day": self._day},
        )

    def _eval_per_service_window(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        ps = self.policy.get("perService") or {}
        cfg = (ps.get(intent.payee) or {}).get("window")
        configured = any(entry.get("window") is not None for entry in ps.values())
        if cfg is None:
            return {
                "id": "per-service-window",
                "rule": "per-service-window",
                "configured": configured,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": "policy sets no per-service rolling window cap",
            }
        acc = self._service_window.get(f"{intent.payee}:{intent.asset}")
        return _spend_ceiling(
            "per-service-window",
            f"per-service {cfg['windowSeconds']}s rolling cap",
            f"for {intent.payee}",
            cfg["cap"],
            True,
            acc.sum(now) if acc else 0,
            amount,
            {"kind": "sliding", "seconds": cfg["windowSeconds"]},
        )

    def _eval_per_resource(
        self,
        rule_id: str,
        name: str,
        intent: PaymentIntent,
        amount: int,
        now: int,
    ) -> dict[str, Any]:
        per_res = self.policy.get("perResource")
        if not per_res:
            return {
                "id": rule_id,
                "rule": _rule_of(rule_id),
                "configured": False,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": f"policy sets no {name}",
            }
        evaluated: list[dict[str, Any]] = []
        for key, entry in _match_resource_entries(per_res, intent.resource):
            r_key = f"{key}:{intent.asset}"
            if rule_id == "per-resource":
                evaluated.append(
                    _spend_ceiling(
                        "per-resource",
                        "per-resource cap",
                        f"for {key}",
                        entry.get("cap"),
                        True,
                        self._resource_spend.get(r_key, 0),
                        amount,
                        {"kind": "lifetime"},
                    )
                )
            elif rule_id == "per-resource-daily":
                evaluated.append(
                    _spend_ceiling(
                        "per-resource-daily",
                        "per-resource daily cap",
                        f"for {key}",
                        entry.get("dailyCap"),
                        True,
                        self._resource_daily.get(r_key, 0),
                        amount,
                        {"kind": "utc-day", "day": self._day},
                    )
                )
            else:
                wcfg = entry.get("window")
                if wcfg is None:
                    evaluated.append(
                        {
                            "id": rule_id,
                            "rule": "per-resource-window",
                            "configured": True,
                            "outcome": "not-applicable",
                            "limit": None,
                            "current": None,
                            "projected": None,
                            "window": None,
                            "detail": (
                                f"perResource entry for {key} sets no rolling window"
                            ),
                        }
                    )
                else:
                    acc = self._resource_window.get(r_key)
                    evaluated.append(
                        _spend_ceiling(
                            "per-resource-window",
                            f"per-resource {wcfg['windowSeconds']}s rolling cap",
                            f"for {key}",
                            wcfg["cap"],
                            True,
                            acc.sum(now) if acc else 0,
                            amount,
                            {"kind": "sliding", "seconds": wcfg["windowSeconds"]},
                        )
                    )

        for item in evaluated:
            if item["outcome"] == "fail":
                return item
        passing = [item for item in evaluated if item["outcome"] == "pass"]
        if passing:
            return min(
                passing,
                key=lambda item: (
                    int(item["limit"] or "0") - int(item["projected"] or "0")
                ),
            )
        if evaluated:
            return evaluated[0]
        return {
            "id": rule_id,
            "rule": _rule_of(rule_id),
            "configured": True,
            "outcome": "not-applicable",
            "limit": None,
            "current": None,
            "projected": None,
            "window": None,
            "detail": f"no perResource entry matches resource {intent.resource}",
        }

    def _eval_rate_limit(self, intent: PaymentIntent, now: int) -> dict[str, Any]:
        if self._rate_limiter is None:
            return {
                "id": "rate-limit",
                "rule": "rate-limit",
                "configured": False,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": "policy sets no rate limit",
            }
        return self._rate_limiter.evaluate(intent.payee, now)

    def _eval_anomaly(
        self, intent: PaymentIntent, amount: int, now: int
    ) -> dict[str, Any]:
        max_spend = (self.policy.get("anomaly") or {}).get("maxSpendPerMinute")
        if max_spend is None:
            return {
                "id": "anomaly",
                "rule": "anomaly",
                "configured": False,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": "policy sets no anomaly stop",
            }
        limit = _parse_amount(max_spend)
        current = sum(
            amt
            for amt, asset, ts in self._anomaly_samples
            if ts >= now - WINDOW_MS and asset == intent.asset
        )
        projected = current + amount
        fails = projected > limit
        return {
            "id": "anomaly",
            "rule": "anomaly",
            "configured": True,
            "outcome": "fail" if fails else "pass",
            "limit": str(limit),
            "current": str(current),
            "projected": str(projected),
            "window": {"kind": "sliding", "seconds": WINDOW_MS // 1000},
            "detail": (
                f"anomaly stop: projected minute spend {projected} exceeds max {limit}"
                if fails
                else (
                    f"anomaly stop: projected minute spend {projected} "
                    f"within max {limit}"
                )
            ),
        }

    def _eval_adaptive_anomaly(
        self, intent: PaymentIntent, amount: int
    ) -> dict[str, Any]:
        cfg = (self.policy.get("anomaly") or {}).get("adaptive")
        if cfg is None:
            return {
                "id": "anomaly-adaptive",
                "rule": "anomaly-adaptive",
                "configured": False,
                "outcome": "not-applicable",
                "limit": None,
                "current": None,
                "projected": None,
                "window": None,
                "detail": "policy sets no adaptive anomaly detector",
            }
        sens_num = int(cfg["sensitivity"]["numerator"])
        sens_den = int(cfg["sensitivity"]["denominator"])
        scope = cfg.get("scope", "asset")
        akey = intent.asset if scope == "asset" else f"{intent.asset}:{intent.payee}"
        det = self._adaptive.get(akey)
        samples = det.samples if det else 0
        baseline = det.baseline if det and det.baseline is not None else 0
        deviation = det.deviation if det else 0
        observed = (det.bucket_spend if det else 0) + amount
        threshold = baseline + _trunc_div(deviation * sens_num, sens_den)
        fails = samples >= cfg["warmupPeriods"] and observed * FIXED_SCALE > threshold
        t_floor = _trunc_div(threshold, FIXED_SCALE)
        b_floor = _trunc_div(baseline, FIXED_SCALE)
        if fails:
            detail = (
                f"adaptive anomaly stop: observed rate {observed} exceeds "
                f"threshold {t_floor} (baseline {b_floor})"
            )
        elif samples < cfg["warmupPeriods"]:
            detail = (
                f"adaptive anomaly warm-up: {samples} of "
                f"{cfg['warmupPeriods']} completed periods"
            )
        else:
            detail = (
                f"adaptive anomaly stop: observed rate {observed} within "
                f"threshold {t_floor} (baseline {b_floor})"
            )
        return {
            "id": "anomaly-adaptive",
            "rule": "anomaly-adaptive",
            "configured": True,
            "outcome": "fail" if fails else "pass",
            "limit": str(t_floor),
            "current": str(b_floor),
            "projected": str(observed),
            "window": {"kind": "sliding", "seconds": WINDOW_MS // 1000},
            "detail": detail,
        }


def create_policy_engine(
    policy: dict[str, Any],
    *,
    clock: Callable[[], int] | None = None,
    reservation_ttl_ms: int = DEFAULT_RESERVATION_TTL_MS,
) -> PolicyEngine:
    """Create a validated ``PolicyEngine`` from a policy dict."""
    return PolicyEngine(policy, clock=clock, reservation_ttl_ms=reservation_ttl_ms)
