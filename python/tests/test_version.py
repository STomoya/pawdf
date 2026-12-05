"""Tests for `pawdf.__version__`."""

from __future__ import annotations

from importlib.metadata import version

import pawdf


def test_version_matches_installed_package_metadata() -> None:
    """`__version__` matches the installed distribution's own metadata version."""
    assert pawdf.__version__ == version('pawdf')
