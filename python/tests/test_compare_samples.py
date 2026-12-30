"""Tests for the script that exports the sample PDFs and compares two exports."""

from __future__ import annotations

import hashlib
import json
import re
from http.client import IncompleteRead
from typing import TYPE_CHECKING

import pytest

from tests.test_document import FONT_RES, _pdf
from validation import export_samples as samples

if TYPE_CHECKING:
    from pathlib import Path

_BODY = b'BT /F1 10 Tf 50 600 Td (a line of body text that is long enough to count here) Tj ET '
_SHA = '0' * 64


def _title(text: bytes, y: int, size: int = 20) -> bytes:
    return b'BT /F1 %d Tf 50 %d Td (%s) Tj ET ' % (size, y, text)


def _with_bookmarks(content: bytes, top: bytes, *below: bytes) -> bytes:
    """A PDF with one bookmark and others inside it."""
    root = b'<< /First 7 0 R >>'
    first = b'<< /Title (%s) %s >>' % (top, b'/First 8 0 R' if below else b'')
    nested = [b'<< /Title (%s) /Next %d 0 R >>' % (t, 9 + i) for i, t in enumerate(below)]
    return _pdf(content, FONT_RES, extra=(root, first, *nested), catalog_extra=b'/Outlines 6 0 R')


def _saved(folder: Path, name: str, data: bytes) -> Path:
    pdf = folder / f'{name}.pdf'
    folder.mkdir(exist_ok=True)
    pdf.write_bytes(data)
    out = folder / 'out'
    assert samples.save(out, [pdf]) == 0
    return out


def test_save_writes_pages_and_figures(tmp_path: Path) -> None:
    """Each PDF becomes a Markdown file with a mark before each page."""
    out = _saved(tmp_path, 'one', _pdf(_title(b'Big', 700) + _BODY, FONT_RES))
    text = (out / 'one.md').read_text(encoding='utf-8')
    assert text.startswith('<!-- page 1 -->\n\n# Big\n\na line of body text')
    [(name, figures)] = json.loads((out / 'summary.json').read_text(encoding='utf-8')).items()
    assert (name, figures['pages'], figures['diagnostics']) == ('one', 1, {})
    assert figures['sha256'] == hashlib.sha256((tmp_path / 'one.pdf').read_bytes()).hexdigest()


def test_save_goes_on_after_a_broken_pdf(tmp_path: Path) -> None:
    """A PDF that cannot be read is reported, and the others are still exported."""
    bad, good = tmp_path / 'bad.pdf', tmp_path / 'good.pdf'
    bad.write_bytes(b'not a pdf')
    good.write_bytes(_pdf(_BODY, FONT_RES))
    out = tmp_path / 'out'
    assert samples.save(out, [bad, good]) == 1
    assert (out / 'good.md').exists()
    assert not (out / 'bad.md').exists()
    assert 'error' in json.loads((out / 'summary.json').read_text(encoding='utf-8'))['bad']
    [total] = samples.compare(out, out)
    assert total.startswith('0 of 2 files changed')


def test_save_again_drops_the_last_export(tmp_path: Path) -> None:
    """`diff -r` must not see files of an earlier run, and other files stay."""
    a, b = tmp_path / 'a.pdf', tmp_path / 'b.pdf'
    for pdf in (a, b):
        pdf.write_bytes(_pdf(_BODY, FONT_RES))
    out = tmp_path / 'out'
    samples.save(out, [a, b])
    (out / 'notes.md').write_text('mine', encoding='utf-8')
    a.write_bytes(b'broken')
    samples.save(out, [a])
    assert sorted(p.name for p in out.iterdir()) == ['notes.md', 'summary.json']


def test_save_refuses_two_files_of_one_name(tmp_path: Path) -> None:
    """One would replace the other without a word."""
    with pytest.raises(SystemExit, match='same name'):
        samples.save(tmp_path / 'out', [tmp_path / 'a' / 'x.pdf', tmp_path / 'b' / 'x.pdf'])


def test_bookmarks_are_compared_with_headings(tmp_path: Path) -> None:
    """Section numbers and case do not matter, a missing heading does, and so does the level."""
    content = _title(b'1. First', 700, 24) + _title(b'Second part', 660, 18) + _BODY
    out = _saved(tmp_path, 'x', _with_bookmarks(content, b'FIRST', b'1.1 Second part', b'Not there'))
    figures = json.loads((out / 'summary.json').read_text(encoding='utf-8'))['x']
    assert figures['bookmarks'] == {'total': 3, 'found': 2, 'steps': 1, 'agree': 1}
    out = _saved(tmp_path, 'y', _with_bookmarks(content, b'Second part', b'First'))
    figures = json.loads((out / 'summary.json').read_text(encoding='utf-8'))['y']
    assert figures['bookmarks'] == {'total': 2, 'found': 2, 'steps': 1, 'agree': 0}


def test_title_used_twice_does_not_tell_a_level(tmp_path: Path) -> None:
    """It is found, but which of its headings the bookmark means is not known."""
    content = _title(b'Notes', 740, 24) + _title(b'First', 700, 24) + _title(b'Notes', 660, 18) + _BODY
    out = _saved(tmp_path, 'x', _with_bookmarks(content, b'First', b'Notes'))
    figures = json.loads((out / 'summary.json').read_text(encoding='utf-8'))['x']
    assert figures['bookmarks'] == {'total': 2, 'found': 2, 'steps': 0, 'agree': 0}


def test_heading_answers_for_one_bookmark(tmp_path: Path) -> None:
    """Of several bookmarks with one title, only as many are found as there are headings."""
    content = _title(b'First', 740, 24) + _title(b'9. Results', 700, 18) + _BODY
    out = _saved(tmp_path, 'x', _with_bookmarks(content, b'First', b'4.4 Results', b'5.7 Results'))
    figures = json.loads((out / 'summary.json').read_text(encoding='utf-8'))['x']
    assert figures['bookmarks'] == {'total': 3, 'found': 2, 'steps': 0, 'agree': 0}


def test_number_can_be_the_title(tmp_path: Path) -> None:
    """A version is not a section number, though it looks like one."""
    content = _title(b'3.9 0.2.3 (2011)', 740, 24) + _title(b'3.10 0.2.4 (2011)', 700, 24) + _BODY
    out = _saved(tmp_path, 'x', _with_bookmarks(content, b'0.2.3 (2011)', b'0.2.4 (2011)'))
    figures = json.loads((out / 'summary.json').read_text(encoding='utf-8'))['x']
    assert (figures['bookmarks']['found'], figures['bookmarks']['steps']) == (2, 1)


def _export(folder: Path, files: dict[str, list[str]], **figures: object) -> Path:
    folder.mkdir()
    summary = {}
    for name, pages in files.items():
        text = '\n\n'.join(f'<!-- page {i} -->\n\n{p}' for i, p in enumerate(pages, 1))
        (folder / f'{name}.md').write_text(text, encoding='utf-8')
        marks = {'total': 0, 'found': 0, 'steps': 0, 'agree': 0}
        base = {'sha256': _SHA, 'pages': len(pages), 'seconds': 0.1, 'diagnostics': {}, 'bookmarks': marks}
        summary[name] = base | figures
    (folder / 'summary.json').write_text(json.dumps(summary), encoding='utf-8')
    return folder


def test_compare_same_exports(tmp_path: Path) -> None:
    """Files without a change give no line, even with a text that is on the page twice."""
    line = 'a text of more than forty-five letters and spaces'
    old, new = (_export(tmp_path / d, {'a': ['text'], 'b': [f'{line}\nother {line}\n{line}']}) for d in ('old', 'new'))
    [total] = samples.compare(old, new)
    assert total.startswith('0 of 2 files changed')


def test_compare_counts_tables_headings_and_words(tmp_path: Path) -> None:
    """New tables and headings are counted, and markup is not a word."""
    old = _export(tmp_path / 'old', {'a': ['Name one two', 'gone here', '日本語']})
    table = '| Name | one |\n|---|---|\n| two | &amp; |\n\n<table><tr><td colspan="2">new</td></tr></table>'
    new = _export(tmp_path / 'new', {'a': [table, '## here', '日本 語']})
    line = samples.compare(old, new)[0]
    assert line.startswith('a: ')
    assert 'pages changed 3 of 3' in line
    assert 'tables 0 -> 2' in line
    assert 'headings 0 -> 1' in line
    assert "lost 1 word: 'gone'" in line
    assert "gained 1 word: 'new'" in line


def test_compare_does_not_take_less_than_for_a_tag(tmp_path: Path) -> None:
    """Only markup is left out of the words, not the text between two signs."""
    old = _export(tmp_path / 'old', {'a': [r'n < m and k > 3, \<b> too']})
    new = _export(tmp_path / 'new', {'a': ['n < m']})
    assert "lost 5 words: 'and', 'k', '3', 'b', 'too'" in samples.compare(old, new)[0]
    row = '| a <b | {} | c > d |'.format
    old = _export(tmp_path / 'old2', {'a': ['a <b', 'lost', 'c > d', row('gone')]})
    new = _export(tmp_path / 'new2', {'a': ['a <b', '', 'c > d', row('')]})
    assert "lost 2 words: 'lost', 'gone'" in samples.compare(old, new)[0]


def test_compare_does_not_count_image_references(tmp_path: Path) -> None:
    """The name the export gives an image is in no PDF; its description is."""
    old = _export(tmp_path / 'old', {'a': ['text']})
    figure = '<table><tr><td><img data-index="3" data-bbox="1 2 3 4" alt=""></td></tr></table>'
    new = _export(tmp_path / 'new', {'a': [f'text ![a cat](pawdf:image/3) ![](pawdf:figure)\n{figure}']})
    line = samples.compare(old, new)[0]
    assert "gained 2 words: 'a', 'cat'" in line


def test_compare_finds_changed_order(tmp_path: Path) -> None:
    """Long texts in another order on the same page are reported with the page."""
    a, b = 'the first paragraph ' * 4, 'the second paragraph ' * 4
    old = _export(tmp_path / 'old', {'a': ['x', f'{a}\n\n{b}']})
    new = _export(tmp_path / 'new', {'a': ['x', f'{b}\n\n{a}']})
    assert 'other order on page 2' in samples.compare(old, new)[0]


def test_compare_reports_figures_and_missing_files(tmp_path: Path) -> None:
    """Diagnostics, bookmarks, another PDF and a file on one side only each show."""
    old = _export(tmp_path / 'old', {'a': ['x'], 'gone': ['x']})
    marks = {'total': 4, 'found': 3, 'steps': 2, 'agree': 1}
    figures = {'diagnostics': {'layout_limit': 2}, 'bookmarks': marks, 'sha256': '1' * 64}
    new = _export(tmp_path / 'new', {'a': ['x'], 'extra': ['x']}, **figures)
    first, extra, gone, total = samples.compare(old, new)
    assert 'not the same PDF' in first
    assert 'layout_limit +2' in first
    assert 'bookmarks found 0/0 -> 3/4, levels 0/0 -> 1/2' in first
    assert extra == f'extra: only in {tmp_path / "new"}'
    assert gone == f'gone: only in {tmp_path / "old"}'
    assert total.startswith('1 of 1 files changed')


def test_compare_reports_a_new_failure(tmp_path: Path) -> None:
    """A PDF that one version cannot export is not a crash of the comparison."""
    old = _export(tmp_path / 'old', {'a': ['x']})
    new = _export(tmp_path / 'new', {'a': ['x']})
    (new / 'summary.json').write_text('{"a": {"sha256": "", "error": "boom"}}', encoding='utf-8')
    assert samples.compare(old, new)[0] == f'a: {tmp_path / "new"} failed: boom'


def test_fetch_keeps_only_the_listed_bytes(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """A download with another checksum, or none at all, leaves no file."""
    good = hashlib.sha256(b'good').hexdigest()
    listed = [
        samples.Sample(n, f'https://example.org/{n}', good) for n in ('down', 'cut', 'odd', 'changed', 'here', 'good')
    ]
    (tmp_path / 'here.pdf').write_bytes(b'mine')

    def download(url: str) -> bytes:
        if url.endswith('down'):
            msg = 'no route'
            raise OSError(msg)
        if url.endswith('cut'):
            part = b'go'
            raise IncompleteRead(part)
        if url.endswith('odd'):
            msg = 'Invalid IPv6 URL'
            raise ValueError(msg)
        assert not url.endswith('here')
        return url.rsplit('/', 1)[1].encode()

    monkeypatch.setattr(samples, '_download', download)
    assert samples.fetch(tmp_path, listed) == 1
    assert {p.name: p.read_bytes() for p in tmp_path.iterdir()} == {'good.pdf': b'good', 'here.pdf': b'mine'}
    assert samples.fetch(tmp_path, listed[-1:]) == 0
    capsys.readouterr()
    assert samples.fetch(tmp_path, [listed[4]]) == 1
    assert 'here: ' in capsys.readouterr().out


def test_list_is_well_formed() -> None:
    """Names are plain and unique, addresses are https, checksums are SHA-256."""
    listed = samples.listed()
    assert len({s.name for s in listed}) == len(listed) > 0
    for s in listed:
        assert re.fullmatch(r'[a-z0-9][a-z0-9._-]*', s.name)
        assert s.url.startswith('https://')
        assert re.fullmatch(r'[0-9a-f]{64}', s.sha256)
