"""Objects built on first access are the same on every later access."""

from __future__ import annotations

import subprocess
import sys

import pawdf
from tests.test_document import FONT_RES, _pdf


def _image(entries: bytes, sample: bytes) -> bytes:
    head = b'<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray '
    return head + entries + b' /Length 1 >>\nstream\n' + sample + b'\nendstream'


def test_page_content() -> None:
    """Lists, image data and soft masks are built once; repr does not depend on it."""
    ops = b'/Span BMC BT /F1 10 Tf (a) Tj ET EMC 0 0 m 1 1 l S /Im Do'
    res = b'<< /Font << /F1 5 0 R >> /XObject << /Im 6 0 R >> >>'
    images = (_image(b'/SMask 7 0 R', b'\x01'), _image(b'', b'\x02'))
    c = pawdf.Document(_pdf(ops, res, extra=images))[0].content()
    before = repr(c)
    assert before == 'PageContent(glyphs=1, paths=1, images=1, fonts=1, marked_contents=1, diagnostics=0)'
    for name in ('glyphs', 'paths', 'images', 'fonts', 'marked_contents', 'diagnostics'):
        assert getattr(c, name) is getattr(c, name)
    assert repr(c) == before
    i = c.images[0]
    assert i.data is i.data
    assert i.data == b'\x01'
    mask = i.smask
    assert mask is not None
    assert i.smask is mask
    assert mask.data is mask.data
    assert mask.data == b'\x02'


def test_no_soft_mask() -> None:
    """An image without a soft mask says so on every access."""
    res = b'<< /XObject << /Im 6 0 R >> >>'
    [i] = pawdf.Document(_pdf(b'/Im Do', res, extra=(_image(b'', b'\x01'),)))[0].content().images
    assert i.smask is None
    assert i.smask is None


def test_layout_and_tables() -> None:
    """Every level of a layout and of its tables is built once."""
    rules = b' '.join(
        [b'%d %d m %d %d l' % (10, y, 110, y) for y in (790, 770, 750)]
        + [b'%d %d m %d %d l' % (x, 790, x, 750) for x in (10, 60, 110)]
    )
    text = b' S BT /F1 10 Tf 20 776 Td (ab) Tj 50 0 Td (cd) Tj ET'
    page = pawdf.Document(_pdf(rules + text, FONT_RES))[0]
    found = pawdf.layout.pdfminer(page)
    assert repr(found) == f'Layout(blocks={len(found.blocks)}, diagnostics=0)'
    assert found.blocks is found.blocks
    block = found.blocks[0]
    before = repr(block)
    assert block.lines is block.lines
    assert repr(block) == before
    assert block.lines[0].words is block.lines[0].words
    tables = pawdf.layout.tables_ruled(page)
    assert repr(tables) == 'Tables(tables=1, diagnostics=0)'
    assert tables.tables is tables.tables
    table = tables.tables[0]
    assert repr(table) == 'Table(rows=2, cols=2, cells=4)'
    assert table.cells is table.cells
    cell = table.cells[0].layout
    assert table.cells[0].layout is cell
    assert [b.text for b in cell.blocks] == ['ab']
    assert cell.diagnostics == []


def test_structure_tree() -> None:
    """Roots and children are built once, and an element outlives its tree and document."""
    tree = (b'<< /K 7 0 R >>', b'<< /S /Div /P 6 0 R /K 8 0 R >>', b'<< /S /P /P 7 0 R >>')
    t = pawdf.Document(_pdf(b'', extra=tree, catalog_extra=b'/StructTreeRoot 6 0 R')).structure_tree()
    assert repr(t) == 'StructTree(roots=1, diagnostics=0)'
    assert t.roots is t.roots
    (div,) = t.roots
    before = repr(div)
    del t
    assert div.children is div.children
    assert repr(div) == before
    [p] = div.children
    assert isinstance(p, pawdf.StructElement)
    assert p.role == 'P'


_REENTER = """
import gc, sys
import pawdf

doc = pawdf.Document(sys.stdin.buffer.read())
cases = {
    'glyphs': lambda: doc[0].content(),
    'roots': doc.structure_tree,
    'children': lambda: doc.structure_tree().roots[0],
}
name = sys.argv[1]
busy = False

def hook(phase, info):
    global busy
    if not busy:
        busy = True
        seen.append(getattr(obj, name))
        busy = False

# Which allocation starts a collection depends on the count so far, so try several offsets:
# one of them collects while the list is being built.
for offset in range(4):
    obj, seen = cases[name](), []
    gc.collect()
    gc.set_threshold(1)
    pad = [[] for _ in range(offset)]
    gc.callbacks.append(hook)
    got = getattr(obj, name)
    gc.callbacks.remove(hook)
    gc.set_threshold(700)
    assert all(s is got for s in seen)
"""


def test_reading_from_a_gc_hook() -> None:
    """A collector hook reading the attribute being built neither hangs nor gets another list."""
    tree = (b'<< /K 7 0 R >>', b'<< /S /Div /P 6 0 R /K 8 0 R >>', b'<< /S /P /P 7 0 R >>')
    pdf = _pdf(b'BT /F1 10 Tf (a) Tj ET', FONT_RES, extra=tree, catalog_extra=b'/StructTreeRoot 6 0 R')
    for name in ('glyphs', 'roots', 'children'):
        subprocess.run([sys.executable, '-c', _REENTER, name], input=pdf, check=True, timeout=30)
