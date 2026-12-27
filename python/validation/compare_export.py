"""Check that pawdf's HTML export keeps the words pdfium (via pypdfium2) finds on each page.

Run: uv run --group validation python python/validation/compare_export.py PDF [--pages 0,1]

Per page, pdfium's words are aligned with those of the export:

- ``found`` counts the words the export has in any order; the others were lost.
- ``ordered`` counts those in the longest common sequence. pdfium's text follows the content
  stream more closely than reading order, so a low value is a hint to look, not an error.

Words the export leaves out on purpose are not counted: running headers and footers
(``ExportPage.removed``) and, on tagged pages, marked content tagged ``Artifact``. Text inside tagged
figures and the labels of tagged lists are left out on purpose too, but are reported as missing.
pdfium also joins some words the export keeps apart, and the other way round, mostly in formulas.

Exits with status 1 when less than ``MIN_FOUND`` of the words are found.
"""

from __future__ import annotations

import argparse
import difflib
import re
import sys
import unicodedata
from collections import Counter
from dataclasses import dataclass, field
from html.parser import HTMLParser
from pathlib import Path

import pypdfium2 as pdfium

import pawdf
from pawdf import export

SHOW = 20
# The lowest share on the sample files was 99.07%, all of it explained by the notes above.
MIN_FOUND = 0.99
CJK = '\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\U00020000-\U0003ffff'
WORD = re.compile(rf'[{CJK}]|[^\W_{CJK}]+')
# pdfium marks a line-end hyphen with U+0002, or U+FFFE in newer versions, sometimes without the
# line break.
BROKEN = re.compile(r'(?<=[^\W\d_])(?:[\x02\ufffe\xad]\s*|[-\u2010]\s*\n\s*)(?=(.))')


@dataclass
class Report:
    """How much of one page's text the export kept."""

    total: int = 0
    found: int = 0
    in_order: int = 0
    missing: list[str] = field(default_factory=list)
    excluded: list[str] = field(default_factory=list)


def words(text: str) -> list[str]:
    """Runs of letters and digits, with words broken across lines joined as the export does."""
    text = BROKEN.sub(lambda m: '' if m[1].islower() else ' ', text)
    return WORD.findall(unicodedata.normalize('NFKC', text))


class _Text(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.parts: list[str] = []

    def handle_data(self, data: str) -> None:
        self.parts.append(data)


def html_text(fragment: str) -> str:
    """The text of an HTML fragment, with its elements on separate lines."""
    parser = _Text()
    parser.feed(fragment)
    parser.close()
    return '\n'.join(parser.parts)


def compare(reference: str, exported: str, excluded: list[str]) -> Report:
    """Find each word of `reference` in `exported`, then in the text left out on purpose."""
    want, have = words(reference), words(exported)
    blocks = difflib.SequenceMatcher(None, want, have, autojunk=False).get_matching_blocks()
    aligned = {i for b in blocks for i in range(b.a, b.a + b.size)}
    used = {j for b in blocks for j in range(b.b, b.b + b.size)}
    left = Counter(w for j, w in enumerate(have) if j not in used)
    out = Counter(w for text in excluded for w in words(text))
    report = Report(total=len(want), found=len(aligned), in_order=len(aligned))
    run: list[str] = []
    for i, w in enumerate(want):
        if i not in aligned and left[w] <= 0 and out[w] <= 0:
            run.append(w)
            continue
        if run:
            report.missing.append(' '.join(run))
            run = []
        if i in aligned:
            continue
        if left[w] > 0:
            left[w] -= 1
            report.found += 1
        else:
            out[w] -= 1
            report.total -= 1
            report.excluded.append(w)
    if run:
        report.missing.append(' '.join(run))
    return report


def artifacts(content: pawdf.PageContent) -> list[str]:
    """The text of the page's artifacts, which the export drops from tagged pages."""
    spans = [m.glyphs for m in content.marked_contents if m.tag == 'Artifact']
    glyphs = content.glyphs if spans else []
    return [''.join(glyphs[i].text for i in span) for span in spans]


def main() -> int:
    """Compare every requested page and print a report."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('pdf', type=Path)
    parser.add_argument('--pages', help='comma-separated 0-based page indices')
    parser.add_argument('--password', default=None, help='password of an encrypted file')
    args = parser.parse_args()

    ours = pawdf.open(args.pdf, password=args.password)
    exported = export.html(ours)
    theirs = pdfium.PdfDocument(args.pdf, password=args.password)
    total = found = 0
    try:
        for i in [int(p) for p in args.pages.split(',')] if args.pages else range(len(ours)):
            page = theirs[i]
            textpage = page.get_textpage()
            text = textpage.get_text_range()
            textpage.close()
            page.close()
            out = exported[i]
            report = compare(text, html_text(out.text), out.removed + artifacts(ours[i].content()))
            total += report.total
            found += report.found
            print(
                f'page {i}: words {report.total} found {report.found} ordered {report.in_order} '
                f'left out {len(report.excluded)}'
            )
            for run in sorted(report.missing, key=len, reverse=True)[:SHOW]:
                print(f'  missing: {run}')
    finally:
        theirs.close()
    share = found / total if total else 1.0
    print(f'found {found} of {total} words ({share:.2%})')
    return int(share < MIN_FOUND)


if __name__ == '__main__':
    sys.exit(main())
