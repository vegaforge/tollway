"""Route table for the Tollway Python SDK.

Maps "METHOD /pattern" keys to paywall configuration.  Implements the same
validation and matching logic as packages/server/src/route-table.ts.
"""

from __future__ import annotations

import re
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

from .errors import TollwayError

HTTP_METHODS: frozenset[str] = frozenset(
    ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE", "CONNECT"]
)

# A callable that returns a string amount given request context.
DynamicPriceFunction = Callable[..., str]

PaywallConfig = dict[str, Any]


# ---------------------------------------------------------------------------
# Path normalisation (identical logic to the TS normalizePath)
# ---------------------------------------------------------------------------

_INVALID_PCT = re.compile(r"%(?![0-9a-fA-F]{2})")
_PCT_ENCODED = re.compile(r"%[0-9a-fA-F]{2}")
_UNRESERVED = re.compile(r"^[A-Za-z0-9\-._~]$")


def _decode_pct(match: re.Match[str]) -> str:
    char = chr(int(match.group(0)[1:], 16))
    return char if _UNRESERVED.match(char) else match.group(0).upper()


def normalize_path(url: str) -> str:
    """Strip query/fragment, validate percent-encoding, trim trailing slashes.

    Raises TollwayError("policy-blocked", ...) for invalid input.
    """
    pathname = url.split("?", 1)[0].split("#", 1)[0] or "/"
    if not pathname.startswith("/"):
        raise TollwayError(
            "policy-blocked",
            f"request path must be absolute: {pathname}",
        )
    if _INVALID_PCT.search(pathname):
        raise TollwayError(
            "policy-blocked",
            "request path contains invalid percent-encoding",
        )
    encoded = _PCT_ENCODED.sub(_decode_pct, pathname)
    # trim trailing slashes (keep root "/")
    end = len(encoded)
    while end > 1 and encoded[end - 1] == "/":
        end -= 1
    return encoded[:end]


# ---------------------------------------------------------------------------
# Internal compiled route
# ---------------------------------------------------------------------------

_PARAM_RE = re.compile(r"^:[A-Za-z_][A-Za-z0-9_]*$")


@dataclass
class _CompiledRoute:
    key: str
    method: str
    pattern: str
    segments: list[str]
    config: PaywallConfig
    prefix_length: int
    static_segments: int


def _compile_entry(key: str, config: PaywallConfig) -> _CompiledRoute:
    sep = key.find(" ")
    method = "" if sep < 0 else key[:sep].upper()
    raw_pattern = "" if sep < 0 else key[sep + 1 :]

    if method not in HTTP_METHODS:
        raise TollwayError("policy-blocked", f"unknown method in route entry: {key}")

    pattern = _normalize_pattern(raw_pattern, key)

    # Validate amounts
    for option in _route_options(config):
        amt = option.get("amount")
        if isinstance(amt, str) and not re.fullmatch(r"[0-9]+", amt):
            raise TollwayError(
                "invalid-amount",
                f"invalid amount in route entry {key}: {amt}",
            )

    segments: list[str] = [] if pattern == "/" else pattern[1:].split("/")
    for seg in segments:
        if seg.startswith(":") and not _PARAM_RE.match(seg):
            raise TollwayError(
                "policy-blocked", f"invalid parameter in route entry: {key}"
            )
        if ":" in seg and not seg.startswith(":"):
            raise TollwayError(
                "policy-blocked", f"invalid parameter in route entry: {key}"
            )

    first_param = next(
        (i for i, s in enumerate(segments) if s.startswith(":")), -1
    )
    if first_param < 0:
        prefix_length = len(pattern) + 1
    else:
        prefix_length = len("/".join(segments[:first_param])) + 1

    static_segments = sum(1 for s in segments if not s.startswith(":"))

    return _CompiledRoute(
        key=key,
        method=method,
        pattern=pattern,
        segments=segments,
        config=dict(config),
        prefix_length=prefix_length,
        static_segments=static_segments,
    )


def _normalize_pattern(path: str, key: str) -> str:
    if not path.startswith("/") or "?" in path or "#" in path:
        raise TollwayError(
            "policy-blocked", f"invalid path pattern in route entry: {key}"
        )
    return normalize_path(path)


def _matches(route: _CompiledRoute, path: str) -> bool:
    path_segs: list[str] = [] if path == "/" else path[1:].split("/")
    if len(route.segments) != len(path_segs):
        return False
    return all(
        seg.startswith(":") or seg == path_segs[i]
        for i, seg in enumerate(route.segments)
    )


def _overlaps_ambiguously(a: _CompiledRoute, b: _CompiledRoute) -> bool:
    if len(a.segments) != len(b.segments):
        return False
    for i, seg in enumerate(a.segments):
        other = b.segments[i]
        if not (seg.startswith(":") or other.startswith(":") or seg == other):
            return False
    return (
        a.prefix_length == b.prefix_length
        and a.static_segments == b.static_segments
    )


# ---------------------------------------------------------------------------
# Public config option helper
# ---------------------------------------------------------------------------


def _route_options(config: PaywallConfig) -> list[dict[str, Any]]:
    if "accepts" in config:
        return [
            {
                "amount": o.get("amount"),
                "asset": o.get("asset"),
                "payTo": o.get("payTo"),
                "network": o.get("network"),
            }
            for o in config["accepts"]
        ]
    return [
        {
            "amount": config.get("amount"),
            "asset": config.get("asset"),
            "payTo": config.get("payTo"),
            "network": config.get("network"),
        }
    ]


# ---------------------------------------------------------------------------
# Public types
# ---------------------------------------------------------------------------


@dataclass
class RouteTableOption:
    """One payment option on a configured route."""

    amount: str | DynamicPriceFunction
    asset: str
    pay_to: str
    network: str


@dataclass
class RouteTableEntry:
    """One fully configured paid route as returned by RouteTable.list()."""

    key: str
    method: str
    pattern: str
    amount: str | DynamicPriceFunction
    asset: str
    pay_to: str
    network: str
    accepts: list[RouteTableOption]
    resource: str | None = None


@dataclass
class RouteTableMatch:
    """Result of a successful route match."""

    resource: str
    """Canonical concrete path; used as the receipt resource."""
    config: PaywallConfig
    """Paywall config from the matched route."""


# ---------------------------------------------------------------------------
# RouteTable
# ---------------------------------------------------------------------------


class RouteTable:
    """Paid routes compiled once at construction time.

    Parameters
    ----------
    routes:
        Mapping of ``"METHOD /pattern"`` keys to paywall configuration dicts.
        Each config dict must include at least ``amount``, ``asset``,
        ``payTo`` and ``network`` (or an ``accepts`` list of such objects).
    """

    def __init__(self, routes: dict[str, PaywallConfig]) -> None:
        entries = [_compile_entry(key, config) for key, config in routes.items()]

        # Duplicate key check
        seen: set[str] = set()
        for entry in entries:
            norm = f"{entry.method} {entry.pattern}"
            if norm in seen:
                raise TollwayError(
                    "policy-blocked",
                    f"duplicate route entry: {entry.key}",
                )
            seen.add(norm)

        # Ambiguous overlap check
        for i in range(len(entries)):
            for j in range(i + 1, len(entries)):
                a, b = entries[i], entries[j]
                if a.method == b.method and _overlaps_ambiguously(a, b):
                    raise TollwayError(
                        "policy-blocked",
                        f"ambiguous route entries: {a.key} and {b.key}",
                    )

        # Sort: longer static prefix wins, then more static segments, then
        # more total segments.
        entries.sort(
            key=lambda e: (e.prefix_length, e.static_segments, len(e.segments)),
            reverse=True,
        )
        self._entries = entries

    def match(self, method: str, url: str) -> RouteTableMatch | None:
        """Find the first matching route for *method* and *url*.

        Returns None when no route matches; unmatched requests pass through.
        """
        canonical_method = method.upper()
        resource = normalize_path(url)
        for entry in self._entries:
            if entry.method == canonical_method and _matches(entry, resource):
                effective_resource = entry.config.get("resource") or resource
                return RouteTableMatch(
                    resource=resource,
                    config={**entry.config, "resource": effective_resource},
                )
        return None

    def list(self) -> list[RouteTableEntry]:
        """Return every configured route."""
        result: list[RouteTableEntry] = []
        for entry in self._entries:
            opts = _route_options(entry.config)
            primary = opts[0] if opts else {}
            accepts = [
                RouteTableOption(
                    amount=o.get("amount", ""),
                    asset=o.get("asset", ""),
                    pay_to=o.get("payTo", ""),
                    network=o.get("network", ""),
                )
                for o in opts
            ]
            result.append(
                RouteTableEntry(
                    key=entry.key,
                    method=entry.method,
                    pattern=entry.pattern,
                    amount=primary.get("amount", ""),
                    asset=primary.get("asset", ""),
                    pay_to=primary.get("payTo", ""),
                    network=primary.get("network", ""),
                    accepts=accepts,
                    resource=entry.config.get("resource"),
                )
            )
        return result
