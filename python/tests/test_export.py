"""Tests for the export binding."""

from __future__ import annotations

import re
from concurrent.futures import ThreadPoolExecutor
from textwrap import dedent
from types import SimpleNamespace
from typing import TYPE_CHECKING, Any

import pytest

import pawdf
from pawdf import export
from tests.test_document import FONT_RES, _pdf

if TYPE_CHECKING:
    from collections.abc import Callable

_CONTENT = b'BT /F1 24 Tf 50 740 Td (Big & bold) Tj ET BT /F1 10 Tf 50 650 Td (a line of body text) Tj ET'
_HTML = '<h1>Big &amp; bold</h1>\n<p>a line of body text</p>'
_MARKDOWN = '# Big & bold\n\na line of body text'


def _doc(content: bytes = _CONTENT) -> pawdf.Document:
    return pawdf.Document(_pdf(content, FONT_RES))


@pytest.mark.parametrize(
    ('whole', 'single', 'text'),
    [
        (export.html, export.html_page, _HTML),
        (export.markdown, export.markdown_page, _MARKDOWN),
    ],
)
def test_formats(
    whole: Callable[[pawdf.Document], list[export.ExportPage]],
    single: Callable[[pawdf.Page], export.ExportPage],
    text: str,
) -> None:
    """Both formats export a document and a single page."""
    doc = _doc()
    [page] = whole(doc)
    assert page.text == str(page) == text
    assert page.removed == page.diagnostics == []
    assert repr(page).startswith('ExportPage(')
    assert single(doc[0]).text == text


def test_page_numbers_are_removed_from_documents_only() -> None:
    """A document export drops page numbers and says so; a page export keeps them."""
    doc = _doc(_CONTENT + b' BT /F1 10 Tf 300 20 Td (- 7 -) Tj ET')
    [page] = export.html(doc)
    assert (page.text, page.removed) == (_HTML, ['- 7 -'])
    single = export.html_page(doc[0])
    assert single.text.endswith('<p>- 7 -</p>')
    assert single.removed == []


def two_pages(content: bytes = _CONTENT) -> pawdf.Document:
    """Two pages with the same content."""
    page = b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources ' + FONT_RES + b' >>'
    return pawdf.Document(_pdf(content, FONT_RES, extra=(page,), kids=b'3 0 R 6 0 R'))


def test_path() -> None:
    """A document export tells the headings open where each page starts."""
    doc = two_pages()
    for whole in (export.html, export.markdown):
        assert [page.path for page in whole(doc)] == [[], [(1, 'Big & bold')]]
    assert export.markdown_page(doc[1]).path == []


def test_continues() -> None:
    """A document export tells the first half of a paragraph cut by the page break."""
    doc = two_pages(b'BT /F1 10 Tf 50 650 Td (and this line is a part of a text) Tj ET')
    for whole in (export.html, export.markdown):
        first, second = whole(doc)
        assert (first.continues, second.continues) == ('', 'and this line is a part of a text ')
    assert export.markdown_page(doc[1]).continues == ''


def test_continues_is_escaped_as_the_text_is() -> None:
    """Text of the document cannot add tags through ``continues``."""
    doc = two_pages(b'BT /F1 10 Tf 50 650 Td (a line with <b> & <script>x</script> in it and) Tj ET')
    [first, second] = export.markdown(doc)
    assert second.continues == first.text + ' '
    assert r'\<script>' in second.continues
    [first, second] = export.html(doc)
    assert f'<p>{second.continues.rstrip()}</p>' == first.text
    assert '&lt;script&gt;' in second.continues


def test_documented_way_to_go_on_from_path() -> None:
    """The example in the module's docstring gives the path of the next page."""
    assert export.__doc__
    example = export.__doc__.split('::\n\n')[1].split('\n\n')[0]
    first, second = export.markdown(two_pages(_CONTENT.replace(b'Big', b'<b>Big')))
    lines: list[tuple[list[tuple[int, str]], str]] = []
    names: dict[str, Any] = {'doc': None, 're': re, 'print': lambda *line: lines.append(line)}
    names['export'] = SimpleNamespace(markdown=lambda _: [first])
    exec(dedent(example), names)
    assert lines == [(second.path, 'a line of body text')]


def test_diagnostics() -> None:
    """Recoveries made while reading the page are passed on."""
    assert export.html_page(_doc(b'Q')[0]).diagnostics[0].kind == 'unbalanced_restore'


def test_settings() -> None:
    """Settings reach layout analysis, are checked, and are keyword-only."""
    untyped: Any = export.html
    doc = _doc(b'BT /F1 10 Tf 50 650 Td (a) Tj 8 0 Td (b) Tj ET')
    assert export.markdown(doc)[0].text == 'a b'
    assert export.markdown(doc, word_margin=0)[0].text == 'ab'
    with pytest.raises(ValueError, match='boxes_flow'):
        export.html(doc, boxes_flow=2.0)
    with pytest.raises(TypeError):
        untyped(doc, 0.5)


def test_page_content_is_refused() -> None:
    """Page content alone lacks the document's structure tree."""
    untyped: Any = export.html_page
    with pytest.raises(TypeError):
        untyped(_doc()[0].content())


def test_threads_share_a_document() -> None:
    """Pages of one document export the same from many threads."""
    page = _doc()[0]
    with ThreadPoolExecutor(8) as pool:
        assert {x.text for x in pool.map(export.html_page, [page] * 200)} == {_HTML}
