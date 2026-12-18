"""Pytest configuration and Hypothesis profiles for Tollway Python tests (#428)."""

from __future__ import annotations

import os

from hypothesis import HealthCheck, settings

# Bounded profile for PR CI runs (used with a fixed --hypothesis-seed in CI).
settings.register_profile(
    "ci",
    max_examples=25,
    deadline=None,
    suppress_health_check=[HealthCheck.too_slow],
)

# Deeper exploration profile for scheduled nightly runs.
settings.register_profile(
    "nightly",
    max_examples=250,
    deadline=None,
    suppress_health_check=[HealthCheck.too_slow],
)

settings.load_profile(os.environ.get("HYPOTHESIS_PROFILE", "ci"))
