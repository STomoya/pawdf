"""Regression tests for the export coverage script. Run with ``uv run --group validation pytest``."""

from __future__ import annotations

from typing import Any

import pytest

compare: Any = pytest.importorskip('validation.compare_export', reason='needs the validation dependency group')


def test_words() -> None:
    """Ligatures, line-end hyphens and CJK text are split the same way on both sides."""
    assert compare.words('of\ufb01ce well-\nknown 日本語') == ['office', 'wellknown', '日', '本', '語']
    assert compare.words('exam\x02ple, Self-\r\nAttention') == ['example', 'Self', 'Attention']


def test_html_text() -> None:
    """Tags separate words, entities are decoded, and attributes are not text."""
    assert compare.html_text('<p>a &amp; b</p><img alt="x"><td>c</td><td>d</td>').split() == ['a', '&', 'b', 'c', 'd']


def test_reordered_text_is_found_but_not_in_order() -> None:
    """Scrambled text is told apart from lost text."""
    report = compare.compare('one two three four', 'three four one two', [])
    assert (report.total, report.found, report.in_order) == (4, 4, 2)
    assert report.missing == []


def test_missing_words_are_joined_into_runs() -> None:
    """Neighbouring lost words are reported together."""
    report = compare.compare('a lost run b gone c', 'a b c', [])
    assert (report.total, report.found) == (6, 3)
    assert report.missing == ['lost run', 'gone']


def test_excluded_words_are_not_missing() -> None:
    """Removed headers do not count, but only as often as they were removed."""
    report = compare.compare('Head body Head', 'body', ['Head'])
    assert (report.total, report.found) == (2, 1)
    assert (report.excluded, report.missing) == (['Head'], ['Head'])
