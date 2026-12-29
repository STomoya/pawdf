"""Pickling result objects, so they can cross a process boundary."""

from __future__ import annotations

import multiprocessing
import pickle
import threading
from concurrent.futures import ProcessPoolExecutor
from typing import TYPE_CHECKING, Any, TypeVar, cast

import pytest

import pawdf
from pawdf import _core, export, layout
from tests.test_document import FONT_RES, _pdf
from tests.test_encryption import _r5_pdf
from tests.test_export import two_pages

if TYPE_CHECKING:
    from collections.abc import Callable
    from pathlib import Path

_SKIP = {'diagnostics'}
_LINE = b'(and this line is a part of a text) Tj '
CUT = b'Q BT /F1 10 Tf 50 650 Td ' + _LINE + b'/F1 24 Tf 0 -100 Td (Title) Tj /F1 10 Tf 0 -100 Td ' + _LINE + b'ET'
T = TypeVar('T')


def _public(obj: object) -> dict[str, Any]:
    out = {}
    for name in dir(obj):
        if name.startswith('_'):
            continue
        value = getattr(obj, name)
        if callable(value):
            if name not in _SKIP:
                continue
            value = value()
        out[name] = value
    return out


def _same(a: object, b: object) -> bool:
    """Whether two values are equal, comparing pawdf objects by their public attributes."""
    if type(a) is not type(b):
        return False
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)):
        return len(a) == len(b) and all(_same(x, y) for x, y in zip(a, b, strict=True))
    if type(a).__module__ == 'pawdf._core':
        pa, pb = _public(a), _public(b)
        return pa.keys() == pb.keys() and all(_same(pa[k], pb[k]) for k in pa)
    return a == b


def _round(x: T) -> T:
    return pickle.loads(pickle.dumps(x))


def _tagged_doc() -> pawdf.Document:
    shows = [(0, 100, 700, b'ab'), (1, 200, 700, b'cd'), (2, 100, 680, b'ef'), (3, 200, 680, b'gh')]
    content = b' '.join(b'/Span << /MCID %d >> BDC BT /F1 10 Tf %d %d Td (%s) Tj ET EMC' % s for s in shows)
    cells = tuple(
        b'<< /S /%s /P %d 0 R /Pg 3 0 R /K %d %s >>' % (role, 8 + i // 2, i, attrs)
        for i, (role, attrs) in enumerate(
            [(b'TH', b''), (b'TH', b''), (b'TD', b'/A << /O /Table /ColSpan 2 >>'), (b'TD', b'')]
        )
    )
    tree = (
        b'<< /Type /StructTreeRoot /K 7 0 R >>',
        b'<< /S /Table /P 6 0 R /K [8 0 R 9 0 R] >>',
        b'<< /S /TR /P 7 0 R /K [10 0 R 11 0 R] >>',
        b'<< /S /TR /P 7 0 R /K [12 0 R 13 0 R] >>',
        *cells,
    )
    return pawdf.Document(_pdf(content, FONT_RES, extra=tree, catalog_extra=b'/StructTreeRoot 6 0 R'))


def _ruled_pdf() -> bytes:
    rules = b' '.join(
        [b'%d %d m %d %d l' % (10, y, 110, y) for y in (790, 770, 750)]
        + [b'%d %d m %d %d l' % (x, 790, x, 750) for x in (10, 60, 110)]
    )
    text = b'BT /F1 10 Tf 20 776 Td (ab) Tj 50 0 Td (cd) Tj -50 -20 Td (ef) Tj 50 0 Td (gh) Tj ET'
    return _pdf(rules + b' S ' + text, FONT_RES)


_RULED_PDF = _ruled_pdf()


def _ruled_page() -> pawdf.Page:
    return pawdf.Document(_RULED_PDF)[0]


_SMASK = (
    b'<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 '
    b'/Length 1 >>\nstream\n\x80\nendstream'
)
_IMAGE = (
    b'<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace [/Indexed /DeviceRGB 1 <ff000000ff00>] '
    b'/BitsPerComponent 8 /SMask 7 0 R /Length 2 >>\nstream\n\x00\x01\nendstream'
)
_CONTENT = (
    b'/P <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (Hi there) Tj ET EMC '
    b'1 0 0 RG 0 0 m 10 10 l 5 5 10 10 20 20 c h S '
    b'q 10 0 0 10 0 0 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x01\x02\x03 EI Q '
    b'q 20 0 0 20 50 50 cm /Im1 Do Q'
)


def _content() -> pawdf.PageContent:
    res = b'<< /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >>'
    return pawdf.Document(_pdf(_CONTENT, res, extra=(_IMAGE, _SMASK)))[0].content()


def _misc_doc() -> pawdf.Document:
    """Outline, a link annotation with a destination, and a text field."""
    extra = (
        (
            b'<< /Type /Annot /Subtype /Link /Rect [1 2 3 4] /Contents (c) /QuadPoints [1 2 3 2 3 4 1 4] '
            b'/Dest [3 0 R /XYZ 10 20 0] >>'
        ),
        b'<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (value) /Rect [5 6 7 8] /P 3 0 R >>',
        b'<< /First 9 0 R /Last 9 0 R >>',
        b'<< /Title (Top) /Parent 8 0 R /First 10 0 R /Last 10 0 R /Dest [3 0 R /Fit] >>',
        b'<< /Title (Child) /Parent 9 0 R /Dest [3 0 R /XYZ 1 2 0] >>',
    )
    res = b'<< >> /Annots [6 0 R 7 0 R]'
    return pawdf.Document(_pdf(b'', res, extra=extra, catalog_extra=b'/AcroForm << /Fields [7 0 R] >> /Outlines 8 0 R'))


def _builders() -> dict[str, Callable[[], object]]:
    tagged = _tagged_doc()
    misc = _misc_doc()

    def first(xs: list[T]) -> T:
        assert xs, 'fixture produced nothing'
        return xs[0]

    def lay() -> layout.Layout:
        return layout.pdfminer(pawdf.Document(_pdf(_CONTENT, FONT_RES))[0])

    def tables() -> layout.Tables:
        return layout.tables_ruled(_ruled_page())

    def encryption() -> pawdf.Encryption:
        enc = pawdf.Document(_r5_pdf(b'', b'own')).encryption
        assert enc is not None
        return enc

    return {
        'Diagnostic': lambda: first(_ruled_diag()),
        'Color': lambda: _content().glyphs[0].fill,
        'FontInfo': lambda: first(_content().fonts),
        'Glyph': lambda: _content().glyphs[1],
        'Path': lambda: first(_content().paths),
        'SoftMask': lambda: _content().images[1].smask,
        'Image': lambda: _content().images[1],
        'PageContent': _content,
        'MarkedContent': lambda: first(_content().marked_contents),
        'Destination': lambda: first(misc[0].annotations().items).dest,
        'OutlineItem': lambda: first(misc.outline().items),
        'Outline': misc.outline,
        'StructElement': lambda: first(tagged.structure_tree().roots),
        'MarkedContentRef': lambda: _first_kind(tagged.structure_tree(), _core.MarkedContentRef),
        'ObjectRef': _object_ref,
        'StructTree': tagged.structure_tree,
        'Annotation': lambda: first(misc[0].annotations().items),
        'Annotations': misc[0].annotations,
        'Widget': lambda: first(first(misc.form_fields().items).widgets),
        'FormField': lambda: first(misc.form_fields().items),
        'FormFields': misc.form_fields,
        'Word': lambda: lay().blocks[0].lines[0].words[0],
        'Line': lambda: lay().blocks[0].lines[0],
        'Block': lambda: lay().blocks[0],
        'Layout': lay,
        'Table': lambda: first(tables().tables),
        'Cell': lambda: first(first(tables().tables).cells),
        'Tables': tables,
        'ExportPage': lambda: export.html(two_pages(CUT))[1],
        'Permissions': lambda: encryption().permissions,
        'Encryption': encryption,
    }


def _ruled_diag() -> list[pawdf.Diagnostic]:
    return layout.tables_ruled(pawdf.Document(_pdf(b'Q', FONT_RES))[0]).diagnostics


def _first_kind(tree: pawdf.StructTree, kind: type[T]) -> T:
    stack = list(tree.roots)
    while stack:
        e = stack.pop()
        for k in e.children:
            if isinstance(k, kind):
                return k
            if isinstance(k, _core.StructElement):
                stack.append(k)
    raise AssertionError(kind)


def _object_ref() -> pawdf.ObjectRef:
    extra = (
        b'<< /Type /StructTreeRoot /K 7 0 R >>',
        b'<< /S /Link /P 6 0 R /Pg 3 0 R /K << /Type /OBJR /Obj 8 0 R >> >>',
        b'<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] >>',
    )
    doc = pawdf.Document(_pdf(b'', b'<< >> /Annots [8 0 R]', extra=extra, catalog_extra=b'/StructTreeRoot 6 0 R'))
    return _first_kind(doc.structure_tree(), _core.ObjectRef)


_NAMES = list(_builders())
_GLYPHS = 2000
_SMALL = 1000


@pytest.mark.parametrize('name', _NAMES)
def test_round_trip(name: str) -> None:
    """Every result class survives pickling with equal attributes."""
    x = _builders()[name]()
    assert type(x).__name__ == name
    assert _same(_round(x), x)


def test_every_result_class_is_covered() -> None:
    """Each pyclass except the handles and exceptions has a round-trip case."""
    classes = {
        n
        for n, v in vars(_core).items()
        if isinstance(v, type) and v.__module__ == 'pawdf._core' and not issubclass(v, BaseException)
    }
    assert classes - {'Document', 'Page'} == set(_NAMES)


def test_round_trip_after_access() -> None:
    """Lists already built as Python objects pickle too."""
    c = _content()
    _ = c.images[1].data, c.images[1].smask, c.fonts, c.glyphs, c.marked_contents
    assert _same(_round(c), c)
    lay = layout.pdfminer(pawdf.Document(_pdf(_CONTENT, FONT_RES))[0])
    _ = lay.blocks[0].lines[0].words
    assert _same(_round(lay), lay)
    t = layout.tables_ruled(_ruled_page())
    _ = t.tables[0].cells[0].layout.blocks
    assert _same(_round(t), t)
    tree = _tagged_doc().structure_tree()
    _ = tree.roots[0].children
    assert _same(_round(tree), tree)


def test_lone_glyph_pickle_is_small() -> None:
    """A glyph pickles alone, not with the page it was read from."""
    content = b'BT /F1 10 Tf ' + b' '.join(b'0 -12 Td (%s) Tj' % (b'x' * 40) for _ in range(50)) + b' ET'
    c = pawdf.Document(_pdf(content, FONT_RES))[0].content()
    assert len(c.glyphs) == _GLYPHS
    g = c.glyphs[0]
    data = pickle.dumps(g)
    assert len(data) < _SMALL
    g2 = pickle.loads(data)
    assert (g2.text, g2.origin, g2.font) == (g.text, g.origin, g.font)


def test_pickle_after_concurrent_build() -> None:
    """Pickling while another thread builds a lazy list sees one state or the other."""
    errors: list[BaseException] = []
    for _ in range(50):
        c = _content()
        barrier = threading.Barrier(8)

        def work(i: int, c: pawdf.PageContent = c, barrier: threading.Barrier = barrier) -> None:
            try:
                barrier.wait()
                if i % 2:
                    _ = c.images, c.fonts
                else:
                    assert _same(_round(c), c)
            except BaseException as e:
                errors.append(e)

        threads = [threading.Thread(target=work, args=(i,)) for i in range(8)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    assert not errors, errors[0]


def test_unpickled_content_feeds_layout() -> None:
    """Unpickled content and trees work as inputs to the layout functions."""
    c = pawdf.Document(_pdf(_CONTENT, FONT_RES))[0].content()
    assert _same(layout.pdfminer(_round(c)), layout.pdfminer(c))
    doc = _tagged_doc()
    c, tree = doc[0].content(), doc.structure_tree()
    assert _same(layout.tables_tagged(_round(c), _round(tree)), layout.tables_tagged(c, tree))


def test_image_with_smask_and_bytes() -> None:
    """Image bytes survive before and after first access."""
    img = _content().images[1]
    fresh = _round(img)
    assert fresh.data == img.data
    assert fresh.smask is not None
    assert img.smask is not None
    assert fresh.smask.data == img.smask.data
    again = _round(img)
    assert again.data == img.data == b'\x00\x01'
    assert again.smask is not None
    assert again.smask.data == b'\x80'


def test_document_and_page_refuse() -> None:
    """Handles do not pickle; the message says what to do instead."""
    doc = pawdf.Document(_pdf(b'', FONT_RES))
    with pytest.raises(TypeError, match='Document cannot be pickled; pass the file path to the worker'):
        pickle.dumps(doc)
    with pytest.raises(TypeError, match='Page cannot be pickled; pass the file path to the worker'):
        pickle.dumps(doc[0])


def _reduced(x: object) -> tuple[Any, str, bytes, tuple[Any, ...]]:
    fn, (name, payload, extras) = cast('tuple[Any, tuple[str, bytes, tuple[Any, ...]]]', x.__reduce__())
    return fn, name, payload, extras


def test_version_mismatch() -> None:
    """A pickle from another pawdf version is refused, naming both versions."""
    fn, name, payload, extras = _reduced(_content().glyphs[0])
    head, rest = payload.split(b'\0', 1)
    assert head == b'pawdf ' + pawdf.__version__.encode()
    with pytest.raises(pickle.UnpicklingError, match=r'0\.0\.0'):
        fn(name, b'pawdf 0.0.0\0' + rest, extras)


def test_corrupt_payloads() -> None:
    """Bad payloads raise UnpicklingError instead of crashing."""
    fn, name, payload, extras = _reduced(_content())
    with pytest.raises(pickle.UnpicklingError):
        fn(name, payload[:-5], extras)
    with pytest.raises(pickle.UnpicklingError):
        fn('Nope', payload, extras)
    with pytest.raises(pickle.UnpicklingError):
        fn(name, payload, (*extras, None))
    c = _content()
    _ = c.fonts
    fn, name, payload, extras = _reduced(c)
    assert isinstance(extras[1], list)
    with pytest.raises(pickle.UnpicklingError):
        fn(name, payload, (extras[0], []))


def _extract(path: str) -> tuple[layout.Layout, layout.Tables]:
    page = pawdf.open(path)[0]
    return layout.pdfminer(page), layout.tables_ruled(page)


def test_process_pool_spawn(tmp_path: Path) -> None:
    """Results return from a spawned worker that opened the file by path."""
    path = tmp_path / 'ruled.pdf'
    page = _ruled_page()
    path.write_bytes(_RULED_PDF)
    ctx = multiprocessing.get_context('spawn')
    with ProcessPoolExecutor(2, mp_context=ctx) as pool:
        lay, tables = pool.submit(_extract, str(path)).result()
    assert lay.blocks[0].text == layout.pdfminer(page).blocks[0].text
    assert isinstance(tables, layout.Tables)
    assert len(tables.tables) == 1
