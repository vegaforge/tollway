"""Optional agent framework integrations for Tollway (#427).

Core ``import tollway`` never imports this package or any framework dependency.
Install the matching extra before importing a framework adapter:

- ``vegaforge-tollway[langchain]`` -> ``tollway.integrations.langchain``
- ``vegaforge-tollway[llamaindex]`` -> ``tollway.integrations.llamaindex``
- ``vegaforge-tollway[openai-agents]`` -> ``tollway.integrations.openai_agents``
"""

from __future__ import annotations

from ._base import (
    DEFAULT_MAX_BODY_BYTES,
    DEFAULT_MAX_DOWNLOAD_BYTES,
    DEFAULT_MAX_REQUEST_BODY_BYTES,
    PAID_FETCH_METHODS,
    PaidFetchConfig,
    PaidFetchExecutor,
    PaidFetchResult,
    ReceiptSummary,
    RemainingBudget,
    SpendRecord,
    SpendTracker,
    create_paid_fetch_executor,
)

__all__ = [
    "DEFAULT_MAX_BODY_BYTES",
    "DEFAULT_MAX_DOWNLOAD_BYTES",
    "DEFAULT_MAX_REQUEST_BODY_BYTES",
    "PAID_FETCH_METHODS",
    "PaidFetchConfig",
    "PaidFetchExecutor",
    "PaidFetchResult",
    "ReceiptSummary",
    "RemainingBudget",
    "SpendRecord",
    "SpendTracker",
    "create_paid_fetch_executor",
]
