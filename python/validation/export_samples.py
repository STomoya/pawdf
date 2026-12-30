"""Export public sample PDFs, and show what differs between two versions of the export.

Run, with the script's own path as SCRIPT::

    uv run python SCRIPT fetch              # download the PDFs listed in export_samples.toml
    uv run python SCRIPT save NEW [PDF ...] # export them, and other PDFs, as Markdown into NEW
    uv run python SCRIPT compare OLD NEW    # one line for each file that changed
    diff -r OLD NEW                         # the changes themselves

For OLD, run the same script with another version of pawdf::

    git worktree add ../pawdf-main main
    uv run --directory ../pawdf-main python $PWD/python/validation/export_samples.py save $PWD/OLD

``compare`` tells what changed, not whether it is better. For headings, the bookmarks of a PDF are
something to go by: ``found`` counts those that have a heading with the same text, ignoring case,
punctuation and section numbers. ``levels`` counts, of the found ones that follow each other, how
often the heading level goes the same way as that of the bookmarks. Neither can always be full, as
some bookmarks are not in the text, and headings without a bookmark are not counted as wrong.
"""

from __future__ import annotations

import argparse
import hashlib
import html
import json
import re
import sys
import time
import tomllib
import unicodedata
import urllib.request
from collections import Counter
from http.client import HTTPException
from itertools import pairwise
from pathlib import Path
from typing import TYPE_CHECKING, Any, NamedTuple

import pawdf
from pawdf import export

if TYPE_CHECKING:
    from collections.abc import Iterable

LIST: Path = Path(__file__).with_suffix('.toml')
FOLDER = Path(__file__).parents[2] / 'local_scratch' / 'export_samples'
MARK = re.compile(r'(?m)^<!-- page \d+ -->$')
HEADING = re.compile(r'(?m)^(#{1,6}) (.*)')
TABLE = re.compile(r'(?m)^\|[-|]+\|$|^<table')
# As the export writes them: a `<` of the text is only escaped when it could open a tag there.
MARKUP = re.compile(r'(?<!\\)</?(?:table|t[rhd]|h[1-6]|p|[ou]l|li|img)(?: [a-z-]+="[^"]*")*>|\]\(pawdf:[^)]*\)')
SECTION = re.compile(r'^\s*(?:(?:chapter|appendix|section|annex)\s+)?(?:\d+|[a-z])(?:\.\d+)*[.:]?\s+', re.IGNORECASE)
CJK = '\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\U00020000-\U0003ffff'
WORD = re.compile(rf'[{CJK}]|[^\W_{CJK}]+')
# Shorter texts repeat too often on a page to tell where one went.
LONG = 45
SHOW = 8


class Sample(NamedTuple):
    """A public PDF: where to get it, and the checksum of the file that is meant."""

    name: str
    url: str
    sha256: str


def listed() -> list[Sample]:
    """The samples in export_samples.toml."""
    return [Sample(**s) for s in tomllib.loads(LIST.read_text(encoding='utf-8'))['sample']]


def _sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _download(url: str) -> bytes:
    request = urllib.request.Request(url, headers={'User-Agent': 'sample-fetch/1.0'})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read()


def fetch(folder: Path, samples: Iterable[Sample]) -> int:
    """Download the samples that are not in `folder`. Returns 1 if one could not be had."""
    folder.mkdir(parents=True, exist_ok=True)
    status = 0
    for s in samples:
        path = folder / f'{s.name}.pdf'
        if path.exists():
            if _sha256(path.read_bytes()) != s.sha256:
                print(f'{s.name}: {path} is not the listed file, delete it to download it again')
                status = 1
            continue
        try:
            data = _download(s.url)
        except (OSError, HTTPException, ValueError) as e:
            print(f'{s.name}: {e} ({s.url})')
            status = 1
            continue
        if _sha256(data) != s.sha256:
            print(f'{s.name}: not the listed file, it may have been replaced ({s.url})')
            status = 1
            continue
        path.write_bytes(data)
        print(f'{s.name}: {len(data)} bytes')
    return status


def _keys(title: str) -> tuple[str, str]:
    """A title without case, spaces and punctuation, then also without its section number."""
    text = unicodedata.normalize('NFKC', html.unescape(title))
    whole, short = (re.sub(r'[\W_]+', '', t).casefold() for t in (text, SECTION.sub('', text)))
    return whole, short or whole


def _bookmarks(doc: pawdf.Document, text: str) -> dict[str, int]:
    """How many bookmarks are headings of `text`, and how often the levels go the same way."""
    levels = []
    headings: dict[str, list[int]] = {}
    for i, m in enumerate(HEADING.finditer(text)):
        levels.append(len(m[1]))
        for key in set(_keys(m[2])):
            headings.setdefault(key, []).append(i)
    marks: list[tuple[tuple[str, str], int]] = []
    todo = [(item, 1) for item in reversed(doc.outline().items)]
    while todo:
        item, level = todo.pop()
        if any(keys := _keys(item.title)):
            marks.append((keys, level))
        todo.extend((child, level + 1) for child in reversed(item.children))
    # Whole titles first: in "0.2.3 (2011)" the number is the title.
    found: dict[int, tuple[str, int]] = {}
    used: set[int] = set()
    for n in (0, 1):
        for i, (keys, _) in enumerate(marks):
            free = [h for h in headings.get(keys[n], []) if h not in used] if i not in found else []
            if free:
                found[i] = keys[n], free[0]
                used.add(free[0])
    # A title that occurs twice does not tell which heading is meant.
    times = Counter(key for keys, _ in marks for key in set(keys))
    clear = [(marks[i][1], levels[h]) for i, (key, h) in sorted(found.items()) if times[key] == len(headings[key]) == 1]
    steps = [((b > a) - (b < a), (y > x) - (y < x)) for (a, x), (b, y) in pairwise(clear)]
    agree = sum(mark == heading for mark, heading in steps)
    return {'total': len(marks), 'found': len(found), 'steps': len(steps), 'agree': agree}


def _export(pdf: Path, to: Path) -> dict[str, Any]:
    data = pdf.read_bytes()
    doc = pawdf.Document(data)
    start = time.perf_counter()
    pages = export.markdown(doc)
    seconds = time.perf_counter() - start
    text = '\n\n'.join(f'<!-- page {i} -->\n\n{p.text}' for i, p in enumerate(pages, 1))
    to.write_text(text + '\n', encoding='utf-8')
    return {
        'sha256': _sha256(data),
        'pages': len(pages),
        'seconds': round(seconds, 3),
        'diagnostics': dict(Counter(d.kind for p in pages for d in p.diagnostics)),
        'bookmarks': _bookmarks(doc, text),
    }


def save(folder: Path, pdfs: list[Path]) -> int:
    """Export each PDF to `folder` as Markdown, with figures in summary.json. Returns 1 if one failed."""
    if len({p.stem for p in pdfs}) < len(pdfs):
        sys.exit('two PDFs have the same name')
    folder.mkdir(parents=True, exist_ok=True)
    last = folder / 'summary.json'
    for name in json.loads(last.read_text(encoding='utf-8')) if last.exists() else ():
        (folder / f'{name}.md').unlink(missing_ok=True)
    summary: dict[str, Any] = {}
    for pdf in pdfs:
        try:
            figures = _export(pdf, folder / f'{pdf.stem}.md')
        except (OSError, pawdf.PdfError) as e:
            summary[pdf.stem] = {'error': str(e)}
            print(f'{pdf.stem}: failed: {e}')
            continue
        summary[pdf.stem] = figures
        marks = figures['bookmarks']
        print(
            f'{pdf.stem}: pages {figures["pages"]}, bookmarks found {marks["found"]}/{marks["total"]}, '
            f'levels {marks["agree"]}/{marks["steps"]}, {figures["seconds"]:.2f} s'
        )
    last.write_text(json.dumps(summary, indent=1), encoding='utf-8')
    return int(any('error' in f for f in summary.values()))


def _words(text: str) -> Counter[str]:
    text = html.unescape(MARKUP.sub(' ', MARK.sub('', text)))
    return Counter(WORD.findall(unicodedata.normalize('NFKC', text)))


def _word_change(verb: str, words: Counter[str]) -> list[str]:
    count = words.total()
    shown = ', '.join(repr(w) for w, _ in words.most_common(SHOW))
    more = ', ...' if len(words) > SHOW else ''
    return [f'{verb} {count} word{"s" if count > 1 else ""}: {shown}{more}'] if count else []


def _reordered(old: str, new: str) -> bool:
    """Whether long texts that are once on both pages follow each other in another order."""
    a, b = ([x for x in t.splitlines() if len(x) >= LONG and not TABLE.match(x) and x[0] != '|'] for t in (old, new))
    places = [b.index(x) for x in a if a.count(x) == 1 and b.count(x) == 1]
    return places != sorted(places)


def _changes(old: str, new: str, was: dict[str, Any], now: dict[str, Any]) -> list[str]:
    out = [] if was['sha256'] == now['sha256'] else ['not the same PDF']
    a, b = MARK.split(old)[1:], MARK.split(new)[1:]
    if len(a) != len(b):
        out.append(f'pages {len(a)} -> {len(b)}')
    if changed := sum(x.strip() != y.strip() for x, y in zip(a, b, strict=False)):
        out.append(f'pages changed {changed} of {len(b)}')
    for what, pattern in (('tables', TABLE), ('headings', HEADING)):
        before, after = len(pattern.findall(old)), len(pattern.findall(new))
        if before != after:
            out.append(f'{what} {before} -> {after}')
    before, after = _words(old), _words(new)
    out += _word_change('lost', before - after) + _word_change('gained', after - before)
    if pages := [str(i) for i, (x, y) in enumerate(zip(a, b, strict=False), 1) if _reordered(x, y)]:
        out.append(f'other order on page {", ".join(pages)}')
    kinds = was['diagnostics'], now['diagnostics']
    for kind in sorted({*kinds[0], *kinds[1]}):
        if more := kinds[1].get(kind, 0) - kinds[0].get(kind, 0):
            out.append(f'{kind} {more:+}')
    if was['bookmarks'] != now['bookmarks']:
        x, y = was['bookmarks'], now['bookmarks']
        out.append(
            f'bookmarks found {x["found"]}/{x["total"]} -> {y["found"]}/{y["total"]}, '
            f'levels {x["agree"]}/{x["steps"]} -> {y["agree"]}/{y["steps"]}'
        )
    return out


def compare(old: Path, new: Path) -> list[str]:
    """A line for each file that differs between two folders written by `save`, and a last one for all."""
    was, now = (json.loads((d / 'summary.json').read_text(encoding='utf-8')) for d in (old, new))
    lines = []
    seconds = [0.0, 0.0]
    both = was.keys() & now.keys()
    for name in sorted(was.keys() | now.keys()):
        if name not in both:
            lines.append(f'{name}: only in {old if name in was else new}')
            continue
        errors = [f'{d} failed: {f["error"]}' for d, f in ((old, was[name]), (new, now[name])) if 'error' in f]
        if errors:
            if was[name] != now[name]:
                lines.append(f'{name}: {"; ".join(errors)}')
            continue
        seconds = [seconds[0] + was[name]['seconds'], seconds[1] + now[name]['seconds']]
        a, b = ((d / f'{name}.md').read_text(encoding='utf-8') for d in (old, new))
        if changes := _changes(a, b, was[name], now[name]):
            lines.append(f'{name}: {"; ".join(changes)}')
    count = len(lines) - len(was.keys() ^ now.keys())
    lines.append(f'{count} of {len(both)} files changed; export took {seconds[0]:.1f} s -> {seconds[1]:.1f} s')
    return lines


def main() -> int:
    """Run one of the three commands."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest='command', required=True)
    commands.add_parser('fetch', help='download the listed PDFs that are missing')
    add = commands.add_parser('save', help='export the listed PDFs')
    add.add_argument('folder', type=Path)
    add.add_argument('pdf', type=Path, nargs='*', help='other PDFs to export too')
    add = commands.add_parser('compare', help='show what differs between two exports')
    add.add_argument('old', type=Path)
    add.add_argument('new', type=Path)
    args = parser.parse_args()
    if args.command == 'fetch':
        return fetch(FOLDER, listed())
    if args.command == 'compare':
        print('\n'.join(compare(args.old, args.new)))
        return 0
    paths = [FOLDER / f'{s.name}.pdf' for s in listed()]
    missing = [p for p in paths if not p.exists()]
    if missing:
        print(f'{len(missing)} listed PDFs are missing, run fetch')
    return save(args.folder, [p for p in paths if p.exists()] + args.pdf)


if __name__ == '__main__':
    sys.exit(main())
