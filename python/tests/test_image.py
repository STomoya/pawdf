"""Tests for the Pillow image helper."""

from __future__ import annotations

import io
import subprocess
import sys

import pytest

import pawdf
from tests.test_document import _pdf

pytest.importorskip('PIL')
from PIL import Image, __version__

from pawdf.image import to_pil

RGB = b'/DeviceRGB'
GRAY = b'/DeviceGray'
CMYK = b'/DeviceCMYK'
READS_CMYK_PALETTES = int(__version__.split('.')[0]) >= 13  # noqa: PLR2004
INVERT_CMYK = b'/Decode [1 0 1 0 1 0 1 0]'


def _xobject(entries: bytes, data: bytes) -> bytes:
    head = b'<< /Type /XObject /Subtype /Image %s /Length %d >>\nstream\n' % (entries, len(data))
    return head + data + b'\nendstream'


def _image(  # noqa: PLR0917
    data: bytes,
    size: tuple[int, int],
    space: bytes | None = GRAY,
    bpc: int | None = 8,
    extra: bytes = b'',
    mask: bytes | None = None,
) -> pawdf.Image:
    """The image read back from a PDF that draws it; `mask` is a whole soft mask object."""
    entries = b'/Width %d /Height %d ' % size
    if bpc:
        entries += b'/BitsPerComponent %d ' % bpc
    if space:
        entries += b'/ColorSpace ' + space + b' '
    if mask:
        entries += b'/SMask 7 0 R '
    objects = (_xobject(entries + extra, data), *([mask] if mask else []))
    pdf = _pdf(b'q 10 0 0 10 0 0 cm /Im1 Do Q', b'<< /XObject << /Im1 6 0 R >> >>', extra=objects)
    [image] = pawdf.Document(pdf)[0].content().images
    return image


def _mask(data: bytes, size: tuple[int, int], extra: bytes = b'') -> bytes:
    entries = b'/ColorSpace /DeviceGray /BitsPerComponent 8 /Width %d /Height %d ' % size
    return _xobject(entries + extra, data)


def _pixels(image: Image.Image) -> list[object]:
    width, height = image.size
    return [image.getpixel((x, y)) for y in range(height) for x in range(width)]


def _file(image: Image.Image, kind: str, **options: object) -> bytes:
    out = io.BytesIO()
    image.save(out, kind, **options)
    return out.getvalue()


def _near(image: Image.Image, color: tuple[int, ...]) -> bool:
    """Whether every pixel is `color`, give or take what JPEG loses."""
    lossy = 3
    bands = [band.tobytes() for band in image.split()]
    return len(bands) == len(color) and all(
        abs(v - c) <= lossy for band, c in zip(bands, color, strict=True) for v in band
    )


@pytest.mark.parametrize(
    ('space', 'bpc', 'size', 'data', 'mode', 'pixels'),
    [
        (GRAY, 1, (3, 2), b'\xbf\x5f', 'L', [255, 0, 255, 0, 255, 0]),
        (GRAY, 2, (4, 1), b'\x1b', 'L', [0, 85, 170, 255]),
        (GRAY, 4, (2, 1), b'\x1f', 'L', [17, 255]),
        (GRAY, 8, (2, 1), b'\x01\xfe', 'L', [1, 254]),
        (GRAY, 16, (2, 1), b'\x12\x34\xff\xff', 'L', [0x12, 255]),
        (RGB, 4, (1, 2), b'\x12\x30\xf0\x80', 'RGB', [(17, 34, 51), (255, 0, 136)]),
        (RGB, 8, (2, 1), b'\x01\x02\x03\x04\x05\x06', 'RGB', [(1, 2, 3), (4, 5, 6)]),
        (RGB, 16, (1, 1), b'\x01\xff\x02\xff\x03\xff', 'RGB', [(1, 2, 3)]),
        (CMYK, 8, (1, 1), b'\x01\x02\x03\x04', 'CMYK', [(1, 2, 3, 4)]),
        (b'[/CalRGB << /WhitePoint [1 1 1] >>]', 8, (1, 1), b'\x01\x02\x03', 'RGB', [(1, 2, 3)]),
        (b'[/CalGray << /WhitePoint [1 1 1] >>]', 8, (1, 1), b'\x07', 'L', [7]),
        (None, 8, (1, 1), b'\x07', 'L', [7]),
    ],
)
def test_samples(  # noqa: PLR0917
    space: bytes | None, bpc: int, size: tuple[int, int], data: bytes, mode: str, pixels: list[object]
) -> None:
    """Samples of every depth are scaled to 8 bits, without the padding bits of a row."""
    image = to_pil(_image(data, size, space, bpc))
    assert (image.mode, image.size, _pixels(image)) == (mode, size, pixels)


@pytest.mark.parametrize(
    ('space', 'bpc', 'data', 'decode', 'pixels'),
    [
        (GRAY, 1, b'\x40', b'[1 0]', [255, 0]),
        (GRAY, 8, b'\x01\xff', b'[1 0]', [254, 0]),
        (GRAY, 8, b'\x00\xff', b'[0 0.5]', [0, 128]),
        (GRAY, 8, b'\x00\xff', b'[-1 2]', [0, 255]),
        (RGB, 8, b'\x01\x02\x03\x04\x05\x06', b'[1 0 0 1 0 1]', [(254, 2, 3), (251, 5, 6)]),
        (GRAY, 8, b'\x01\xff', b'[1 0 1]', [1, 255]),
        (GRAY, 8, b'\x01\xff', b'[]', [1, 255]),
    ],
)
def test_decode(space: bytes, bpc: int, data: bytes, decode: bytes, pixels: list[object]) -> None:
    """``/Decode`` maps each component; one of the wrong length is ignored."""
    assert _pixels(to_pil(_image(data, (2, 1), space, bpc, b'/Decode ' + decode))) == pixels


@pytest.mark.parametrize(
    ('base', 'bpc', 'data', 'extra', 'pixels'),
    [
        (b'/DeviceRGB 1 <0A0B0C 141516>', 1, b'\x40', b'', [(10, 11, 12), (20, 21, 22)]),
        (b'/DeviceRGB 1 <0A0B0C 141516>', 1, b'\x40', b'/Decode [1 0]', [(20, 21, 22), (10, 11, 12)]),
        (b'/DeviceGray 2 <0A0B0C>', 4, b'\x02', b'', [(10, 10, 10), (12, 12, 12)]),
        (b'/DeviceCMYK 1 <00000000 FF000000>', 8, b'\x00\x01', b'', [(255, 255, 255), (0, 255, 255)]),
        (b'/DeviceRGB 0 <0A0B0C>', 8, b'\x00\x05', b'', [(10, 11, 12), (10, 11, 12)]),
    ],
)
def test_indexed(base: bytes, bpc: int, data: bytes, extra: bytes, pixels: list[object]) -> None:
    """Indexed images keep their palette, in RGB; an index past it means its last color (§8.6.6.3)."""
    image = to_pil(_image(data, (2, 1), b'[/Indexed ' + base + b']', bpc, extra))
    assert (image.mode, _pixels(image.convert('RGB'))) == ('P', pixels)


@pytest.mark.parametrize(('extra', 'pixels'), [(b'', [0, 255, 0]), (b'/Decode [1 0]', [255, 0, 255])])
def test_stencil(extra: bytes, pixels: list[int]) -> None:
    """A stencil mask is black where it paints."""
    image = to_pil(_image(b'\x5f', (3, 1), None, 1, b'/ImageMask true ' + extra))
    assert (image.mode, _pixels(image)) == ('1', pixels)


@pytest.mark.parametrize(
    ('space', 'data', 'mode', 'color'),
    [
        (GRAY, b'\x07', 'LA', (7,)),
        (RGB, b'\x01\x02\x03', 'RGBA', (1, 2, 3)),
        (CMYK, b'\x00\x00\x00\x00', 'RGBA', (255, 255, 255)),
        (b'[/Indexed /DeviceRGB 0 <0A0B0C>]', b'\x00', 'RGBA', (10, 11, 12)),
    ],
)
def test_soft_mask(space: bytes, data: bytes, mode: str, color: tuple[int, ...]) -> None:
    """A soft mask becomes the alpha channel, after its own ``/Decode``."""
    image = to_pil(_image(data * 2, (2, 1), space, mask=_mask(b'\x00\x40', (2, 1), b'/Decode [1 0]')))
    assert (image.mode, _pixels(image)) == (mode, [(*color, 255), (*color, 191)])


def test_soft_mask_of_another_size() -> None:
    """A soft mask is stretched over the image."""
    image = to_pil(_image(bytes(16), (4, 4), mask=_mask(b'\x00\xff\x00\xff', (2, 2))))
    alpha = image.getchannel('A')
    assert alpha.size == (4, 4)
    assert (alpha.getpixel((0, 0)), alpha.getpixel((3, 3))) == (0, 255)


def test_soft_mask_larger_than_its_image() -> None:
    """The image is enlarged, as the mask can hold the shape of text over a plain color."""
    checkers = bytes([0, 255, 255, 0])
    image = to_pil(_image(b'\x01\x02\x03', (1, 1), RGB, mask=_mask(checkers, (2, 2))))
    assert (image.mode, image.size) == ('RGBA', (2, 2))
    assert _pixels(image) == [(1, 2, 3, a) for a in checkers]


def test_soft_mask_across_its_image() -> None:
    """The result has the size of one of the two, so a long and a tall one do not multiply."""
    image = to_pil(_image(bytes(8), (8, 1), mask=_mask(bytes(4), (1, 4))))
    assert image.size == (8, 1)


def test_jpeg() -> None:
    """JPEG samples come out as the PDF means them: Pillow inverts CMYK ones, a PDF does not."""
    dct = b'/Filter /DCTDecode '
    for mode, space, color in [('L', GRAY, (90,)), ('RGB', RGB, (200, 100, 50)), ('CMYK', CMYK, (200, 10, 20, 30))]:
        data = _file(Image.new(mode, (8, 8), color), 'JPEG', quality=95)
        image = to_pil(_image(data, (8, 8), space, extra=dct))
        stored = tuple(255 - c for c in color) if mode == 'CMYK' else color
        assert (image.mode, image.size) == (mode, (8, 8))
        assert _near(image, stored)
    image = to_pil(_image(data, (8, 8), CMYK, extra=dct + INVERT_CMYK))
    assert _near(image, color)


def test_jpx() -> None:
    """Without a color space the file says its own, and ``/Decode`` does not apply (§7.4.9)."""
    source = Image.new('RGB', (16, 16), (200, 100, 50))
    data = _file(source, 'JPEG2000')
    image = to_pil(_image(data, (16, 16), None, extra=b'/Filter /JPXDecode /Decode [1 0 1 0 1 0]'))
    assert (image.mode, image.getpixel((3, 3))) == ('RGB', (200, 100, 50))


def test_deep_jpx() -> None:
    """16-bit gray is scaled to 8 bits, not clipped."""
    data = _file(Image.new('I;16', (16, 16), 0x1234), 'JPEG2000')
    image = to_pil(_image(data, (16, 16), GRAY, extra=b'/Filter /JPXDecode'))
    assert (image.mode, image.getpixel((3, 3))) == ('L', 0x12)


def test_jpx_reads_samples_in_the_declared_space() -> None:
    """The PDF's color space wins over the file's (§7.4.9): four components need not be RGBA."""
    # Without the JP2 header nothing says what the components are, and old Pillow cannot write CMYK.
    data = _file(Image.new('RGBA', (16, 16), (200, 10, 20, 30)), 'JPEG2000', no_jp2=True)
    image = to_pil(_image(data, (16, 16), CMYK, extra=b'/Filter /JPXDecode'))
    assert (image.mode, image.getpixel((3, 3))) == ('CMYK', (200, 10, 20, 30))


@pytest.mark.parametrize('space', [None, RGB])
def test_jpx_opacity_is_ignored(space: bytes | None) -> None:
    """Opacity inside the file counts only when ``/SMaskInData`` says so, and by default it does not."""
    data = _file(Image.new('RGBA', (16, 16), (200, 100, 50, 0)), 'JPEG2000')
    image = to_pil(_image(data, (16, 16), space, extra=b'/Filter /JPXDecode'))
    assert (image.mode, image.getpixel((3, 3))) == ('RGB', (200, 100, 50))


def _box(kind: bytes, data: bytes) -> bytes:
    return (8 + len(data)).to_bytes(4, 'big') + kind + data


def _palettized(image: Image.Image, space: int, palette: bytes) -> bytes:
    """A JPEG 2000 file with a palette box; `space` is the enumerated color space of its colors."""
    data = _file(image, 'JPEG2000')
    colr = data.index(b'colr') + 7
    data = data[:colr] + space.to_bytes(4, 'big') + data[colr + 4 :]
    start = data.index(b'jp2h') - 4
    end = start + int.from_bytes(data[start : start + 4], 'big')
    return data[:start] + _box(b'jp2h', data[start + 8 : end] + _box(b'pclr', palette)) + data[end:]


@pytest.mark.parametrize(('mode', 'sample'), [('L', 1), ('LA', (1, 0))])
@pytest.mark.parametrize(
    ('space', 'result'),
    [
        (None, ('RGB', (4, 5, 6))),
        (RGB, ('RGB', (4, 5, 6))),
        (b'[/Indexed /DeviceRGB 1 <0A0B0C 141516>]', ('P', (20, 21, 22))),
    ],
)
def test_jpx_with_a_palette(
    mode: str, sample: int | tuple[int, int], space: bytes | None, result: tuple[str, object]
) -> None:
    """A palette in the file gives RGB, without its opacity, unless the PDF has its own."""
    data = _palettized(Image.new(mode, (16, 16), sample), 16, b'\x00\x02\x03\x07\x07\x07' + bytes(range(1, 7)))
    image = to_pil(_image(data, (16, 16), space, extra=b'/Filter /JPXDecode'))
    assert (image.mode, image.convert('RGB').getpixel((3, 3))) == result


@pytest.mark.skipif(not READS_CMYK_PALETTES, reason='older Pillow cannot read a CMYK palette')
@pytest.mark.parametrize(('extra', 'pixel'), [(b'', (200, 10, 20, 30)), (INVERT_CMYK, (55, 245, 235, 225))])
def test_jpx_with_a_cmyk_palette(extra: bytes, pixel: tuple[int, ...]) -> None:
    """Pillow would read the palette's colors as RGB."""
    palette = b'\x00\x02\x04\x07\x07\x07\x07' + bytes([0, 0, 0, 0, 200, 10, 20, 30])
    data = _palettized(Image.new('L', (16, 16), 1), 12, palette)
    image = to_pil(_image(data, (16, 16), CMYK, extra=b'/Filter /JPXDecode ' + extra))
    assert (image.mode, image.getpixel((3, 3))) == ('CMYK', pixel)


def test_jpx_decode() -> None:
    """``/Decode`` applies to JPEG 2000 data in a declared space, to a stencil and to a soft mask."""
    jpx = b'/Filter /JPXDecode /Decode [1 0] '
    data = _file(Image.new('L', (16, 16), 40), 'JPEG2000')
    image = to_pil(_image(data, (16, 16), GRAY, extra=jpx))
    assert (image.mode, image.getpixel((3, 3))) == ('L', 215)
    mask = to_pil(_image(bytes(256), (16, 16), mask=_mask(data, (16, 16), jpx)))
    assert mask.getpixel((3, 3)) == (0, 215)
    white = _file(Image.new('L', (16, 16), 255), 'JPEG2000')
    stencil = to_pil(_image(white, (16, 16), None, 1, jpx + b'/ImageMask true'))
    assert (stencil.mode, stencil.getpixel((3, 3))) == ('1', 0)


@pytest.mark.parametrize(
    ('space', 'extra', 'name'),
    [
        (GRAY, b'/Filter /CCITTFaxDecode', 'ccitt'),
        (GRAY, b'/Filter /JBIG2Decode', 'jbig2'),
        (b'[/Lab << /WhitePoint [1 1 1] >>]', b'', 'lab'),
        (b'[/Separation /Spot /DeviceGray 9 0 R]', b'', 'separation'),
        (b'[/Indexed [/Lab << /WhitePoint [1 1 1] >>] 0 <000000>]', b'', 'lab'),
    ],
)
def test_unsupported(space: bytes, extra: bytes, name: str) -> None:
    """What cannot be shown faithfully is refused by name."""
    with pytest.raises(ValueError, match=name):
        to_pil(_image(bytes(8), (1, 1), space, extra=extra))


@pytest.mark.parametrize(
    ('extra', 'bpc'),
    [
        (b'/Filter /Unknown', 8),
        (b'/Filter [/ASCIIHexDecode /Unknown]', 8),
        (b'/Filter [/Unknown /DCTDecode]', 8),
        (b'/Filter [/Unknown /JPXDecode]', None),
        (b'/Filter /Crypt /DecodeParms << /Name /Other >>', 8),
        (b'/Filter (FlateDecode)', 8),
    ],
)
def test_unknown_filter(extra: bytes, bpc: int | None) -> None:
    """Data that a filter pawdf does not know left undecoded is not taken for samples."""
    image = _image(b'00000000', (2, 2), extra=extra, bpc=bpc)
    assert image.kind == 'unknown'
    with pytest.raises(ValueError, match='unknown'):
        to_pil(image)


def test_unknown_filter_of_a_mask() -> None:
    """A soft mask is no different."""
    image = _image(bytes(4), (2, 2), mask=_mask(bytes(4), (2, 2), b'/Filter /Unknown '))
    assert image.smask
    assert (image.kind, image.smask.kind) == ('samples', 'unknown')
    with pytest.raises(ValueError, match='unknown'):
        to_pil(image)


@pytest.mark.parametrize('name', [b'Unknown', b'DCTDecode'])
def test_undecoded_palette(name: bytes) -> None:
    """A palette left undecoded has no colors to show."""
    palette = b'<< /Filter /%s /Length 6 >>\nstream\nNOISE!\nendstream' % name
    entries = b'/Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace [/Indexed /DeviceRGB 1 7 0 R]'
    objects = (_xobject(entries, b'\x00\x01'), palette)
    pdf = _pdf(b'/Im1 Do', b'<< /XObject << /Im1 6 0 R >> >>', extra=objects)
    [image] = pawdf.Document(pdf)[0].content().images
    assert (image.color_space, image.indexed) == ('unknown', None)
    with pytest.raises(ValueError, match='unknown'):
        to_pil(image)


def test_damaged_data_is_samples() -> None:
    """What a known filter made of damaged data is real."""
    image = _image(b'0910x', (2, 1), extra=b'/Filter /ASCIIHexDecode')
    assert image.kind == 'samples'
    assert _pixels(to_pil(image)) == [9, 16]


def test_short_data_is_padded() -> None:
    """Missing samples, already reported by the reader, are zeros."""
    assert _pixels(to_pil(_image(b'\x09', (2, 2)))) == [9, 0, 0, 0]


def test_huge_samples_are_refused(monkeypatch: pytest.MonkeyPatch) -> None:
    """Raw samples have the size limit of ``Image.open``."""
    image = _image(bytes(9), (3, 3))
    monkeypatch.setattr(Image, 'MAX_IMAGE_PIXELS', 4)
    with pytest.raises(Image.DecompressionBombError):
        to_pil(image)
    monkeypatch.setattr(Image, 'MAX_IMAGE_PIXELS', None)
    assert to_pil(image).size == (3, 3)


def test_broken_jpeg() -> None:
    """Broken files raise in the call, not when the image is first used."""
    data = _file(Image.effect_noise((64, 64), 50), 'JPEG')
    for broken in (data[: len(data) // 2], b'nothing'):
        with pytest.raises(OSError):  # noqa: PT011
            to_pil(_image(broken, (64, 64), extra=b'/Filter /DCTDecode'))


def test_without_pillow() -> None:
    """Only ``pawdf.image`` needs Pillow, and says how to get it."""
    code = "import sys; sys.modules['PIL'] = None; import pawdf; import pawdf.image"
    run = subprocess.run([sys.executable, '-c', code], capture_output=True, text=True, check=False)
    assert 'ImportError' in run.stderr
    assert 'pawdf[image]' in run.stderr
