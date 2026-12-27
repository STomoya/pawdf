"""Images as Pillow images. Needs Pillow, which ``pip install pawdf[image]`` adds.

``to_pil`` converts an image the PDF stores. A figure drawn with lines and text has none; crop it
from a rendered page instead, for example with pypdfium2 and the ``data-bbox`` of the HTML export::

    scale = 2
    picture = pypdfium2.PdfDocument(path)[number].render(scale=scale).to_pil()
    figure = picture.crop([round(v * scale) for v in bbox])
"""

from __future__ import annotations

import io
import math

from pawdf._core import Image, SoftMask

try:
    from PIL import Image as PILImage
    from PIL import ImageChops
except ImportError as e:
    msg = 'pawdf.image needs Pillow; install it with: pip install pawdf[image]'
    raise ImportError(msg) from e

__all__ = ['to_pil']

# The reader sizes samples without a color space as one component.
_COMPONENTS = {None: 1, 'gray': 1, 'cal_gray': 1, 'indexed': 1, 'rgb': 3, 'cal_rgb': 3, 'cmyk': 4}
_MODES = {1: 'L', 3: 'RGB', 4: 'CMYK'}
# A JPEG 2000 file can hold a palette, and opacity with it.
_OWN_PALETTE = ('P', 'PA')


def to_pil(image: Image) -> PILImage.Image:
    """Convert an image to a Pillow image of 8 bits per component.

    The mode follows the image: ``'L'``, ``'RGB'``, ``'CMYK'``, ``'P'`` for indexed images, ``'1'``
    for stencil masks, which are black where they paint. With a soft mask it is ``'LA'`` for gray
    and ``'RGBA'`` for the rest; if their sizes differ, the one with
    fewer pixels is resized to the other. ``/Decode`` is
    applied. Colors are not managed: calibrated and ICC-based spaces are read as plain gray, RGB
    or CMYK. Missing samples are zeros.

    A ``/Mask`` (color key or stencil) and the opacity inside a JPEG 2000 file are not applied, as
    ``Image`` does not have them.

    Args:
        image: An image from ``PageContent.images``.

    Returns:
        The image as stored, without the placement, rotation or clipping of the page.

    Raises:
        ValueError: The image or its soft mask is CCITT or JBIG2 data, or its color space is one
            that Pillow cannot show, such as Lab, Separation or DeviceN, or a filter pawdf does not
            know left the data undecoded.
        OSError: The JPEG or JPEG 2000 data is broken.
        PIL.Image.DecompressionBombError: The image is over Pillow's size limit.
    """
    space, indexed = image.color_space, image.indexed
    for name in (space, indexed[0] if indexed else None):
        if name not in _COMPONENTS:
            msg = f'unsupported color space: {name}'
            raise ValueError(msg)
    out = _open(image, _COMPONENTS[space])
    if indexed and out.mode in {'L', *_OWN_PALETTE}:
        out = _palette(out.getchannel(0), image, indexed)
    else:
        out = _decoded(out, image)
    if image.image_mask:
        return out.convert('1', dither=PILImage.Dither.NONE)
    if image.smask:
        alpha = _decoded(_open(image.smask, 1), image.smask).convert('L')
        if out.mode not in {'L', 'LA'}:
            out = out.convert('RGB')
        # One of the two sizes, as the larger width with the larger height could be over Pillow's limit.
        size = max(out.size, alpha.size, key=math.prod)
        out = out.resize(size)
        out.putalpha(alpha.resize(size))
    return out


def _open(image: Image | SoftMask, components: int) -> PILImage.Image:
    """The stored samples, one byte per component, before ``/Decode`` and not yet scaled up."""
    if image.kind == 'samples':
        return _samples(image, components)
    if image.kind == 'jpeg':
        out = PILImage.open(io.BytesIO(image.data), formats=['JPEG'])
        # Pillow inverts every CMYK JPEG; a PDF asks for that with /Decode.
        return ImageChops.invert(out) if out.mode == 'CMYK' else _loaded(out)
    if image.kind == 'jpx':
        out = _loaded(PILImage.open(io.BytesIO(image.data), formats=['JPEG2000']))
        if out.mode == 'I;16':  # Pillow's own conversion clips instead of scaling.
            return PILImage.frombytes('L', out.size, out.tobytes()[1::2])
        if out.mode == 'RGBA' and components == 4:  # noqa: PLR2004
            return PILImage.frombytes('CMYK', out.size, out.tobytes())
        # shortcut: opacity in the file is dropped, right for the default /SMaskInData 0; use it once the reader
        # exposes that entry.
        return out.convert(out.mode[:-1]) if out.mode in {'LA', 'RGBA'} else out
    msg = f'unsupported image data: {image.kind}'
    raise ValueError(msg)


def _loaded(image: PILImage.Image) -> PILImage.Image:
    image.load()
    return image


def _samples(image: Image | SoftMask, components: int) -> PILImage.Image:
    if not image.bpc:  # Only when an unknown filter left the data undecoded.
        msg = 'unsupported bits per component: 0'
        raise ValueError(msg)
    size = image.width, image.height
    limit = PILImage.MAX_IMAGE_PIXELS
    if limit is not None and size[0] * size[1] > 2 * limit:
        msg = f'image size ({size[0]} x {size[1]}) exceeds the limit of {2 * limit} pixels'
        raise PILImage.DecompressionBombError(msg)
    row = size[0] * components
    length = (row * image.bpc + 7) // 8 * size[1]
    data = image.data[:length].ljust(length, b'\0')
    if image.bpc == 16:  # noqa: PLR2004
        data = data[::2]
    elif image.bpc < 8:  # noqa: PLR2004
        data = PILImage.frombytes('P', (row, size[1]), data, 'raw', f'P;{image.bpc}').tobytes()
    return PILImage.frombytes(_MODES[components], size, data)


def _decoded(out: PILImage.Image, image: Image | SoftMask) -> PILImage.Image:
    if out.mode in _OWN_PALETTE:
        out = _expanded(out)
    bands = len(out.getbands())
    pairs = _decode_pairs(image, bands) or [(0.0, 1.0)] * bands
    return out.point([v for lo, hi in pairs for v in _table(image, lo * 255, hi * 255, 255)])


def _expanded(out: PILImage.Image) -> PILImage.Image:
    """The colors a file's own palette gives, without its opacity."""
    if out.palette is None or out.palette.mode != 'CMYK':
        return out.convert('RGB')
    # Pillow's own conversion reads these colors as RGB.
    colors = out.palette.tobytes().ljust(4 * 256, b'\0')
    index = PILImage.frombytes('L', out.size, out.getchannel(0).tobytes())
    return PILImage.merge('CMYK', [index.point(list(colors[band::4])) for band in range(4)])


def _palette(out: PILImage.Image, image: Image, indexed: tuple[str, int, bytes]) -> PILImage.Image:
    base, last, lookup = indexed
    top = _top(image)
    [(lo, hi)] = _decode_pairs(image, 1) or [(0.0, float(top))]
    out = PILImage.frombytes('P', out.size, out.tobytes().translate(bytes(_table(image, lo, hi, last))))
    colors = PILImage.frombytes(_MODES[_COMPONENTS[base]], (last + 1, 1), lookup)
    out.putpalette(colors.convert('RGB').tobytes())
    return out


def _decode_pairs(image: Image | SoftMask, bands: int) -> list[tuple[float, float]] | None:
    decode = image.decode
    # §7.4.9: it does not apply to a JPEG 2000 file whose own color space is used, stencils aside.
    if isinstance(image, Image) and image.kind == 'jpx' and image.color_space is None and not image.image_mask:
        return None
    if decode is None or len(decode) != 2 * bands:
        return None
    return list(zip(decode[::2], decode[1::2], strict=True))


def _top(image: Image | SoftMask) -> int:
    """The highest value of a stored sample; only the high byte of 16-bit ones is kept."""
    return (1 << min(image.bpc, 8)) - 1 if image.kind == 'samples' else 255


def _table(image: Image | SoftMask, lo: float, hi: float, last: int) -> list[int]:
    """What each stored sample means, from `lo` to `hi`, kept within 0 to `last`."""
    top = _top(image)
    # In this order, max and min also turn a NaN into a number.
    return [int(max(0.0, min(float(last), lo + (hi - lo) * min(v, top) / top)) + 0.5) for v in range(256)]
