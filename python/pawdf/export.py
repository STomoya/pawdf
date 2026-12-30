r"""Export to HTML or Markdown, for feeding text to other programs such as a search index.

``html`` and ``markdown`` export a whole document, one result per page, without running headers,
footers and page numbers. ``html_page`` and ``markdown_page`` export one page as it is.

A tagged PDF's headings, lists, tables and figures come from its structure tree. On other pages,
tables are those of ``pawdf.layout.tables_ruled``, and lists stay plain text. A list label stays in the text
unless the list's own number or bullet stands for it.

Words that the PDF draws after the rest of the page, as programs that make PDF from HTML can do with
emphasised words and links, go back into their line. ``pawdf.layout`` keeps them apart, as pdfminer.six
does. Smaller characters drawn that way, such as the 2 of a chemical formula, stay apart, and so can
words in justified text.

On those other pages a heading is large text, or a bold line on its own. Its level comes from its
section number (``3.2.1`` is level 3); without one, from the numbered headings that look like it, or
if there are none or only a few stray ones, it is below that of larger headings. In
a document whose headings are not numbered by section, it comes from the size. Bold is told by the
font's name, so a font whose name does not say it is missed. A list step that is all bold also counts
as a heading.

``path`` tells the section a page starts in: the headings still open there. Going on from it with the
page's own headings gives the section of any text::

    for page in export.markdown(doc):
        path = page.path
        for line in page.text.splitlines():
            if heading := re.match(r'(#{1,6}) (.*)', line):
                level, title = len(heading[1]), heading[2].replace(r'\<', '<')
                path = [h for h in path if h[0] < level] + [(level, title)]
            elif line:
                print(path, line)

Markdown writes ``<`` in a heading as ``\<``, ``path`` does not. In HTML, look for ``<h1>`` to ``<h6>``
and pass the title to the standard library's ``html.unescape``.

``continues`` is the first half of a paragraph that a page break cut, so ``page.continues + page.text``
in Markdown starts with the whole paragraph. It is a copy: the half stays on the page before, where
footnotes or a table can follow it, so text put together this way has it twice over the document. Of a
paragraph over three pages, it is only the part on the page before. It is escaped as the page's text is; in HTML
it goes after the page's first ``<p>``. A paragraph is found to go on when it does not end like a sentence,
its last line is full, and the next page starts in lowercase, or in Chinese or Japanese. One that goes on
with a capital letter, such as a name or a German noun, is missed.

Pictures are referenced, not included. ``<img data-index="1">`` in HTML and
``![...](pawdf:image/1)`` in Markdown stand for ``page.content().images[1]``, which
``pawdf.image.to_pil`` turns into a Pillow image. A figure drawn without an image
has no index: ``pawdf:figure`` in Markdown. In HTML, ``data-bbox="x0 y0 x1 y1"``
is the picture's place on the page in display space (see ``Page.display_matrix``), for cropping it
from a rendered page.
"""

from __future__ import annotations

from pawdf._core import ExportPage
from pawdf._core import export_html as html
from pawdf._core import export_html_page as html_page
from pawdf._core import export_markdown as markdown
from pawdf._core import export_markdown_page as markdown_page

__all__ = [
    'ExportPage',
    'html',
    'html_page',
    'markdown',
    'markdown_page',
]
