# pawdf

## Export

`pawdf.export` turns a PDF into HTML or Markdown, one result per page, with headings, lists and
tables. Running headers, footers and page numbers are left out and listed in `removed`:

```python
import pawdf
from pawdf import export

for page in export.markdown(pawdf.open('report.pdf')):
    print(page.text, page.removed)
```

`page.path` holds the headings that are still open where the page starts, such as
`[(1, '5 Training'), (2, '5.4 Regularization')]`, so that a search index knows what the text of each
page is about. The module's docstring shows how to go on from it for text further down.

`page.continues` holds the first half of a paragraph that was cut by the page break, so that
`page.continues + page.text` starts with the whole one. It is a copy: the half also stays on the page
before.

Pictures are written as references, such as `![A cat](pawdf:image/0)` for
`page.content().images[0]`. See the module's docstring for their form in HTML.

`pawdf.image.to_pil` turns an image into a [Pillow](https://pillow.readthedocs.io) one, for example
for a model that reads pictures. It needs the optional extra: `pip install pawdf[image]`. It raises
`ValueError` for what Pillow cannot show, such as the CCITT and JBIG2 images of many scanned PDFs.

```python
import re

import pawdf
from pawdf import export
from pawdf.image import to_pil

doc = pawdf.open('report.pdf')
for number, page in enumerate(export.markdown(doc)):
    images = doc[number].content().images
    for index in re.findall(r'\]\(pawdf:image/(\d+)\)', page.text):
        try:
            picture = to_pil(images[int(index)])
        except ValueError as e:
            print(f'page {number}, image {index}: {e}')
            continue
        picture.convert('RGBA').save(f'{number}-{index}.png')
```

[How the export works](docs/export.md) explains the rules: what counts as a heading, a table or a page
header, and what is known to be missed.

## Concurrency

**Use threads.** One `Document` can be shared by any number of threads. Opening a file,
`page.content()`, the layout functions and table detection release the GIL while they run, so
pages are processed in parallel without leaving the process:

```python
from concurrent.futures import ThreadPoolExecutor

import pawdf
from pawdf import layout

doc = pawdf.open('report.pdf')
with ThreadPoolExecutor() as pool:
    layouts = list(pool.map(lambda i: layout.pdfminer(doc[i]), range(len(doc))))
```

Building the Python objects you then read (glyph lists, words) holds the GIL, so the gain depends
on how much Python-side work follows. On a 24-core machine, layout plus ruled-table detection over
200 pages ran 3.5× faster with 4 threads and 5.4× with 8. When every word was also read in Python,
the gain was about 2.7× at 4 threads and did not grow past that.

**Processes are supported too.** Result objects (`PageContent`, `Layout`, `Tables`,
`StructTree`, ...) pickle, so a worker can return them. `Document` and `Page` do not: pass the
file path to the worker and open it there.

```python
from concurrent.futures import ProcessPoolExecutor

import pawdf
from pawdf import layout


def analyze(args):
    path, index = args
    page = pawdf.open(path)[index]
    return layout.pdfminer(page), layout.tables_ruled(page)


if __name__ == '__main__':
    n = len(pawdf.open('report.pdf'))
    with ProcessPoolExecutor() as pool:
        for lay, tables in pool.map(analyze, [('report.pdf', i) for i in range(n)]):
            print(len(lay.blocks), len(tables.tables))
```

A pickle only loads in the pawdf version that wrote it; pickles are for moving results between
processes, not for storage. As with any pickle, only unpickle data you trust.

Forking a process while other threads are using pawdf can deadlock the child, which may inherit a
cache lock in its held state. Use the `spawn` or `forkserver` start method, or fork before
starting threads.

## Third-party data

`crates/pawdf_reader/data/` bundles data derived from these sources. Regenerate it with
`uv run --no-project python scripts/gen_reader_data.py`.

| File | Source | License |
|---|---|---|
| `glyphlist.txt.zz` | Adobe Glyph List and ITC Zapf Dingbats glyph list (`adobe-type-tools/agl-aglfn`) | BSD-3-Clause, `LICENSE-agl.md` |
| `encodings.txt.zz` | Base encoding glyph-name tables from PDFium (`core/fpdfapi/font/cpdf_fontencoding.cpp`) | BSD-3-Clause, `LICENSE-pdfium` |
| `std14.txt.zz` | Glyph widths from the Adobe Core 14 AFM files (via Apache PDFBox) | Adobe AFM notice, `NOTICE-afm.txt` |
| `cmaps.bin` | Predefined CJK CMaps (`adobe-type-tools/cmap-resources`) and `Adobe-*-UCS2` CID-to-Unicode tables (`adobe-type-tools/mapping-resources-pdf`), unmodified, each entry zlib-compressed | BSD-3-Clause, `LICENSE-cmap-resources.md`, `LICENSE-mapping-resources-pdf.txt` |
