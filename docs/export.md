# How the export works

`pawdf.export` turns a PDF into HTML or Markdown. This page explains what it decides on the way, under which conditions, and why. It is for anyone who asks "why is this line not a heading?" and for anyone who changes a rule. For how to call it, see the [README](../README.md#export) and the docstring of `pawdf.export`.

Most PDFs do not say what is a heading, a table or a page number, so much of this is guessing from sizes, fonts and places. Two principles are behind the rules:

- **General rules only.** A rule has to help many documents. One that only saves a single odd document is left out, and that document comes out worse.
- **Losing text is worse than a wrong label.** When a rule is not sure, the text stays, as a plain paragraph.

## Contents

- [Overview](#overview)
- [Tagged or untagged](#tagged-or-untagged)
- [Tagged pages](#tagged-pages)
- [Untagged pages](#untagged-pages): [tables](#1-tables), [lines and paragraphs](#2-lines-and-paragraphs), [body text size](#3-body-text-size), [headers and page numbers](#4-headers-footers-and-page-numbers), [headings](#5-headings), [heading levels](#6-heading-levels)
- [Pictures](#pictures)
- [From page to page](#from-page-to-page)
- [Exporting a single page](#exporting-a-single-page)
- [HTML and Markdown](#html-and-markdown)
- [Known limits](#known-limits)
- [Where the rules are in the code](#where-the-rules-are-in-the-code)

## Overview

```mermaid
flowchart TD
    A[PDF page] --> B{Do its tags point<br>at content?}
    B -- yes --> C[Tagged: structure from the tags]
    B -- no --> D[Untagged: tables, then lines and paragraphs]
    C --> E[All pages together]
    D --> E
    E --> F[Take out headers, footers, page numbers *]
    F --> G[Find headings and their levels *]
    G --> H[Add path and continues]
    H --> I[Write HTML or Markdown]
```

Steps with * only change untagged pages. They need the whole document: a header is known by its repeats, and a heading by how it differs from the rest of the text. This is why exporting a document gives better results than exporting its pages one by one.

On every page, before anything else:

- Text and pictures on layers that are switched off are left out.
- Where the PDF gives replacement text for a piece of content (`/ActualText`), that text is used.
- Invisible text, such as the text layer of a scanned page, is kept. pawdf does no OCR itself.

## Tagged or untagged

A tagged PDF has a structure tree that says what each piece of content is. Each page is judged on its own: it is **tagged** when at least one element of the tree points at text, a drawing or a picture on it, and **untagged** otherwise. A document can have both kinds.

Tags are trusted as they are. If they are poor, for example with every line marked as a paragraph, the export is poor in the same way. The rules for untagged pages do not correct them.

## Tagged pages

| In the export | Comes from |
| --- | --- |
| Heading | `H1` to `H6`, `Title` (level 1), and `H`, whose level is how deep it is in `Sect` elements |
| List | `L` and `LI`, also nested |
| Table | `Table`, `TR`, `TH` and `TD`, with their row and column spans |
| Picture | `Figure`, with its alternate text |
| Paragraph | everything else |

- **Headers and footers** marked as artifacts are left out. They are not listed in `removed`.
- **Content without a tag** is not lost. It is grouped as on an untagged page and added as paragraphs, next to the nearest content in its column.
- **Text inside a figure**, such as the labels of a chart, is part of the picture and is not written. A caption or a table in the figure is.
- **List labels:** bullets are dropped, as the list has its own. When the labels only count (`1.` `2.` `3.`, `a)` `b)`, `i.` `ii.`), the list is numbered from the first one. Any other label, such as `2.3.1`, stays in the text.
- **Table cells** hold text on one line. Pictures in a cell come after the table.
- **A table over several pages** gives each page its own rows.

## Untagged pages

### 1. Tables

Tables are those of `pawdf.layout.tables_ruled`, so both give the same ones. There are two kinds:

- **With a grid:** cells between crossing horizontal and vertical lines. The sides of filled boxes count as lines. The grid needs at least two rows and two columns, and some text. Most of the text must not be turned, as in the grid of a chart.
- **With horizontal lines only:** at least three lines, 50 points or longer, with the same left and right ends. The text between them must stand in at least three clear columns. Each line of text is a row.

Tables without lines are not looked for, because the guess is wrong too often: `pawdf.layout.tables_borderless` is there for documents known to have them. No header row is marked, as nothing in the drawing tells.

Text in a table is out of the way for all steps below, except that it counts for the body text size.

### 2. Lines and paragraphs

Characters are grouped into lines and blocks as pdfminer.six does. Three things are changed after that:

**Words drawn later go back into their line.** Programs that make PDF from HTML can draw links and bold words after the rest of the page. Such a word goes back where it touches the text beside it: the gap is at most 0.1 text heights, and the heights differ by at most a fifth.

**Lines of one paragraph are put together** where wide spacing or an indent put them in different blocks. A line goes on in the next one when all of these hold:

- The first line is *full*: the first word of the next line would not have fitted. This is what tells a wrapped line from one that just ends.
- It is *wide*: at least 10 times as wide as it is high, so not a cell or a label.
- The gap between the two is at most one line height, so no blank line fits.
- Their heights differ by at most 15%, and they overlap sideways.
- The first line has no dot leader, and the next one is not only a page number.

**A block is cut where a heading starts or ends**, so a heading set tight against its text is still found.

When lines are joined, a hyphen between letters goes if the next line starts in lowercase (`compu-` + `ter`), and stays otherwise (`Navier-` + `Stokes`). Chinese and Japanese lines are joined without a space.

Text in each direction is grouped on its own. Turned or slanted text is never a heading.

### 3. Body text size

Headings stand out from the body text, so its size comes first. It is counted over all untagged pages, in half points:

1. If one size has at least half of all characters, it is the body text.
2. If none has, only wide lines count (see above), as the labels of charts can have more characters than the text.
3. If wide lines hold less than half of the characters, as on slides, all text counts after all, and the most common size is taken.

### 4. Headers, footers and page numbers

A line is taken out and listed in `removed` in two cases.

**It is where lines repeat:**

- It is in the top or bottom 15% of the page.
- A page at most two pages away has the same line at the same height, within 8 points. Left and right pages can have their own headers this way.
- Numbers in it are the same, or count with the pages. `Page 3` and `Page 4` match, while `Total 300` and `Total 412` do not.
- Lines like that are at this place on at least three pages, and on at least half of the untagged ones. They can differ from each other, as headers that name the chapter do.

**It is only a page number**, such as `12`, `- 12 -`, `Page 12`, `12 of 40` or `xii`, in the top or bottom 10% of the page. This needs no repeat.

Text at least 1.2 times as large as the body text always stays, as slides can repeat their titles.

A bold line in the top or bottom 10% that is on too few pages for this, but on three or more close to each other, stays as a paragraph and is not taken for a heading.

### 5. Headings

A heading has at most three lines, at least two letters or digits, and is one of these:

| Kind | Conditions |
| --- | --- |
| **Large** | At least 1.2 times the body text size |
| **Bold** | All bold, at least 0.95 times the body text size, on lines of its own |
| **Italic** | All italic, at least 0.95 times the body text size, on lines of its own, and starts with a section number of two parts or more that begins with a digit: `4.1 Data`, not `A.1 Data` |

The size is that of the title's first letter or of most of its characters, whichever is larger. Small capitals and note marks do not make a title small that way. A single large letter, such as a drop cap, does not count.

**Bold and italic come from the font's name**, because the other entries for it are often missing or wrong. Bold names have `Bold`, `Black`, `Heavy`, `Demi`, `Medi`, `CMBX` or `-W6` to `-W9` in them, and italic ones `Ital`, `Obli`, `Slant`, `CMTI` or `SFTI`. A stray symbol of up to 1% of the text can be in another font.

**Bold text is no heading** when it is:

- a part of a sentence. This is looked at when text of the same paragraph is right above it: that line ends in bold or with a hyphen, or the line below goes on in bold or in lowercase. A line with a section number is a heading even if the one below starts in lowercase.
- a caption: `Table 3`, `Figure 2`, `Fig. A.1`, `図1`, `表2`.
- a line of a table of contents: four dots or more in a row.
- one of three or more bold texts on one row, which are the titles of columns.
- without two letters, such as a value in a table.
- in a document that is mostly bold.

**Italic text** needs the section number because captions, quotes, notes and theorems are italic too. The later lines of an italic sentence are no headings even if one starts with a number (`… by Theorem` / `2.1 and assume …`). In a document that is mostly italic, italics make no headings.

**A section number apart from its title** is joined to it: on the same row, at most four font sizes to its left.

### 6. Heading levels

First, it is decided whether the document numbers its sections. It does when one of these holds:

- Two headings have different numbers of two parts or more in the same chapter, such as `3.1` and `3.2`. When only one page is exported, one such number is enough, as the others can be on other pages.
- At least two headings have a number, the numbers only go up over the whole document, and no heading after the first of them looks more important than they do. The steps of a list fail this, as they start again at 1.

A section number is `3`, `3.`, `3.2.1`, `A.` or `A.1`, followed by the title. A part has at most three digits, as a longer one is a year.

**With section numbers:**

- A numbered heading has the level of its number: `3.2.1 Results` is level 3.
- One without a number has the level that most numbered headings with its look have. A look is the size, and whether it is bold or an italic title.
- If no numbered heading looks like it, it is one level below all larger looks.
- If fewer than half of the headings with a look have a number, those numbers cannot put it above a larger look.

**Without section numbers**, the looks are ranked: the largest is level 1, the next level 2 and so on. Of the same size, bold is above the others.

No level is deeper than 6.

## Pictures

Pictures are written as references, not included. On tagged pages, each `Figure` is one. All other images are written unless they are decoration: fewer than 16 pixels on a side, or less than 1% of the page. They are put next to the nearest text in their column.

A drawing without an image in it has a reference only if it is tagged as a figure.

## From page to page

**`path`** holds the headings still open where the page starts. A heading closes those of its level and deeper. Headings inside lists do not count.

**`continues`** is the first half of a paragraph that the page break cut. It is a copy, so the half stays on the page before. It is given when all of these hold:

- The page starts with a paragraph in the size of the text, within half a point.
- The last paragraph of that size on the page before is the first half. Tables, pictures and text of other sizes after it, such as footnotes, are passed over. A heading or a list there means that nothing goes on.
- That half does not end like a sentence (`.` `!` `?` `:` `;` `。` …), and its last line is full, as in [lines and paragraphs](#2-lines-and-paragraphs).
- The page starts in lowercase, or goes on in Chinese or Japanese.

Both work for tagged and untagged pages.

## Exporting a single page

`markdown_page` and `html_page` know only their page, so:

- Headers, footers and page numbers stay.
- The body text size, the headings and their levels come from this page alone.
- `path`, `continues` and `removed` are empty.

## HTML and Markdown

Both are written from the same result, so they have the same text, headings and tables. They differ in form:

| | HTML | Markdown |
| --- | --- | --- |
| Table | `<table>` | a pipe table, or `<table>` if it has spans, header cells below the first row, or mostly missing cells |
| Table without a header row | no `<th>` | an empty header row, as Markdown needs one |
| Picture | `<img data-index="1" data-bbox="…" alt="…">` | `![alt](pawdf:image/1)` |
| Figure without an image | `<img data-bbox="…" alt="…">` | `![alt](pawdf:figure)` |

Bold, italics and links inside a text are not kept. Characters that would start a tag, a list or a heading by mistake are escaped.

## Known limits

These were left as they are on purpose: the rule that would fix them breaks more than it helps, or needs a guess about one kind of document.

**Text**

- Paragraphs with no extra space or indent between them can come out as one.
- A paragraph whose last line happens to be full takes the next one, if no blank line is between them.
- Lists on untagged pages stay plain text.

**Tables**

- Tables without lines, and those with horizontal lines only and fewer than three columns, stay plain text.
- With horizontal lines only, a cell whose text wraps takes several rows.
- A table that goes on on the next page is one table on each page. The later ones can lack the titles of the columns.

**Headers and footers**

- The header of a section that is too short for it to repeat stays.
- Titles that repeat at one place on most pages, in the size of the text, are taken for headers.

**Headings**

- Titles in upright, plain text of the body's size are missed.
- Fonts whose name does not say that they are bold or italic are missed, and so is bold made by drawing the outline.
- Two headings of one look right below each other come out as one, unless the second has a section number.
- A list step that is all bold counts as a heading, and so can a bold label in a drawing.
- A measure at the start of a bold or italic line (`2.5 mg dose`) is read as a section number.
- A wrong or missed heading is wrong in `path` too, up to the next one of its level.

**Paragraphs over a page break**

- A second half that starts with a capital letter or a digit is missed, such as a name or a German noun.
- Lists, table cells and headings that go on are not looked at.

## Where the rules are in the code

The limits above are constants at the top of these files, each with a comment.

| Topic | File |
| --- | --- |
| Order of the steps, `path` | `crates/pawdf_export/src/lib.rs` |
| Tagged pages | `crates/pawdf_export/src/tagged.rs` |
| Untagged pages | `crates/pawdf_export/src/untagged.rs` |
| Pictures, body text size, title size | `crates/pawdf_export/src/draft.rs` |
| Lines of one paragraph | `crates/pawdf_export/src/wrap.rs` |
| Headers, footers and page numbers | `crates/pawdf_export/src/running.rs` |
| Headings and levels | `crates/pawdf_export/src/headings.rs` |
| `continues` | `crates/pawdf_export/src/cut.rs` |
| Hyphens, page numbers, list labels | `crates/pawdf_export/src/text.rs` |
| Writers | `crates/pawdf_export/src/html.rs`, `markdown.rs` |
| Tables | `crates/pawdf_layout/src/table/ruled.rs`, `horizontal.rs` |
| Words drawn later | `crates/pawdf_layout/src/pdfminer/apart.rs` |

To see what a change does to real documents, compare two versions with `python/validation/export_samples.py`.
