//! Route 1: tables from the structure tree of a tagged PDF.

use std::collections::HashMap;
use std::ops::Range;

use pawdf_reader::{Matrix, PageContent, Rect, Rotation, StructElement, StructKid, StructTree};

use super::{Cell, Table, Tables, finite, overlaps, union};
use crate::Error;
use crate::pdfminer::{self, Params};

/// The tables of page `page` in a tagged PDF, from the `Table`, `TR`, `TH` and `TD` elements of
/// `tree` (§14.8.4), in tree order. A table nested in a cell is returned on its own as
/// well, and its text is also in the enclosing cell.
///
/// Rows are `TR` elements in the table, directly or in `THead`, `TBody` or `TFoot`; cells are
/// the `TH` and `TD` elements of a row. Cells take the next free column, after the slots taken
/// by spanning cells, as in HTML. A cell's content is all marked content under it on this
/// page.
///
/// A table is returned when it has glyphs on this page. Rows with content only on other pages
/// are left out, and row indices count every row, so the parts of a table split across pages
/// can be joined. Marked content with no page, or with no sequence on this page, is ignored.
///
/// Boxes are in display space (see [the module](super)); `display` is the page's
/// [`display_matrix`](pawdf_reader::Page::display_matrix). With a `region`, also in display
/// space with corners in any order, only tables whose box overlaps it are returned. Hidden
/// glyphs are left out.
#[allow(clippy::too_many_arguments)]
pub fn tagged(
    content: &PageContent,
    tree: &StructTree,
    page: usize,
    media_box: Rect,
    rotate: Rotation,
    display: &Matrix,
    region: Option<Rect>,
    params: &Params,
) -> Result<Tables, Error> {
    params.validate()?;
    let region = super::region(region)?;
    let mut sequences: Sequences = HashMap::new();
    for m in &content.marked_contents {
        if let Some(mcid) = m.mcid {
            sequences
                .entry((m.stream.map(|r| r.num), mcid))
                .or_default()
                .push(m.glyphs.clone());
        }
    }
    // No sequences, so no table has content here and the tree need not be walked.
    if sequences.is_empty() {
        return Ok(Tables {
            tables: Vec::new(),
            diagnostics: Vec::new(),
        });
    }
    let mut tables = Vec::new();
    for e in &tree.roots {
        find_tables(e, &mut tables);
    }
    let mut kept = Vec::new();
    let here = tables.into_iter().filter(|t| on_page(t, page, &sequences));
    for p in here.filter_map(|t| place(t, page, &sequences)) {
        let boxes: Vec<_> = p
            .cells
            .iter()
            .map(|c| cell_box(content, display, &c.glyphs))
            .collect();
        let Some(bbox) = boxes.iter().flatten().copied().reduce(|a, b| union(&a, &b)) else {
            continue;
        };
        if region.is_some_and(|r| !overlaps(&r, &bbox)) {
            continue;
        }
        kept.push((p, boxes, bbox));
    }
    if kept.is_empty() {
        return Ok(Tables {
            tables: Vec::new(),
            diagnostics: Vec::new(),
        });
    }
    let sets: Vec<Vec<usize>> = kept
        .iter()
        .flat_map(|(p, _, _)| p.cells.iter())
        .map(|c| c.glyphs.iter().flat_map(Range::clone).collect())
        .collect();
    let (layouts, diagnostics) = pdfminer::analyze_sets(content, media_box, rotate, &sets, params)?;
    let mut layouts = layouts.into_iter();
    let mut out = Vec::new();
    for (p, boxes, bbox) in kept {
        let cells = p
            .cells
            .into_iter()
            .zip(boxes)
            .zip(layouts.by_ref())
            .map(|((c, bbox), layout)| Cell {
                row: c.row,
                col: c.col,
                row_span: c.row_span,
                col_span: c.col_span,
                header: c.header,
                bbox,
                layout,
            })
            .collect();
        out.push(Table {
            bbox,
            rows: p.rows,
            cols: p.cols,
            cells,
        });
    }
    Ok(Tables {
        tables: out,
        diagnostics,
    })
}

/// Every `Table` element at or under `e`, in tree order. Recursion is bounded by the reader's
/// depth limit.
fn find_tables<'a>(e: &'a StructElement, out: &mut Vec<&'a StructElement>) {
    if e.standard == "Table" {
        out.push(e);
    }
    for k in elements(e) {
        find_tables(k, out);
    }
}

fn elements(e: &StructElement) -> impl Iterator<Item = &StructElement> {
    e.children.iter().filter_map(|k| match k {
        StructKid::Element(e) => Some(e.as_ref()),
        _ => None,
    })
}

/// The `TR` rows of a table, directly or in `THead`, `TBody` or `TFoot`.
fn rows(table: &StructElement) -> impl Iterator<Item = &StructElement> {
    elements(table).flat_map(|e| {
        let row = (e.standard == "TR").then_some(e);
        let section = matches!(e.standard.as_str(), "THead" | "TBody" | "TFoot")
            .then(|| elements(e).filter(|r| r.standard == "TR"));
        row.into_iter().chain(section.into_iter().flatten())
    })
}

fn row_cells(row: &StructElement) -> impl Iterator<Item = &StructElement> {
    elements(row).filter(|c| matches!(c.standard.as_str(), "TH" | "TD"))
}

/// Calls `f` with the glyph ranges of each sequence under `e` on `page`, in tree order, until it
/// returns true; whether it did.
fn any_sequence(
    e: &StructElement,
    page: usize,
    sequences: &Sequences,
    f: &mut impl FnMut(&[Range<usize>]) -> bool,
) -> bool {
    e.children.iter().any(|k| match k {
        StructKid::Element(e) => any_sequence(e, page, sequences, f),
        StructKid::MarkedContent(m) => {
            m.page == Some(page)
                && sequences
                    .get(&(m.stream.map(|r| r.num), m.mcid))
                    .is_some_and(|s| f(s))
        }
        StructKid::Object(_) => false,
    })
}

/// Whether any cell of the table has content on `page`, without allocating.
fn on_page(table: &StructElement, page: usize, sequences: &Sequences) -> bool {
    rows(table)
        .flat_map(row_cells)
        .any(|c| any_sequence(c, page, sequences, &mut |_| true))
}

struct Part {
    rows: usize,
    cols: usize,
    cells: Vec<RawCell>,
}

struct RawCell {
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
    header: bool,
    /// Glyph index ranges, sorted and merged, so content referenced twice is counted once.
    glyphs: Vec<Range<usize>>,
}

/// Glyph ranges of the marked-content sequences on a page, by `(stream object number, MCID)`.
/// Generations are ignored, as `File::resolve` does.
type Sequences = HashMap<(Option<u32>, u32), Vec<Range<usize>>>;

/// A cell's place on its table's grid.
#[derive(Debug, Clone)]
pub struct Slot<'a> {
    /// The `TH` or `TD` element.
    pub cell: &'a StructElement,
    /// 0-based column.
    pub col: usize,
    /// Rows it spans, within the table.
    pub row_span: usize,
    /// Columns it spans.
    pub col_span: usize,
}

/// Calls `f` with each `TR` of a `Table` element, on any page, and the places of its cells.
/// Returns the number of rows and columns. Rows and columns are counted as for [`tagged`].
pub fn tagged_grid<'a>(
    table: &'a StructElement,
    mut f: impl FnMut(&'a StructElement, &[Slot<'a>]),
) -> (usize, usize) {
    let rows: Vec<&StructElement> = rows(table).collect();
    // Cells spanning down from rows above: the row they end before, and their columns, sorted
    // by first column so each row sweeps them once as its cells move right.
    let mut spanning: Vec<(usize, Range<usize>)> = Vec::new();
    let mut cols = 0;
    let mut slots = Vec::new();
    let mut opened = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        spanning.retain(|(until, _)| *until > r);
        let mut col = 0;
        let mut next = 0;
        slots.clear();
        for cell in row_cells(row) {
            while let Some((_, t)) = spanning.get(next).filter(|(_, t)| t.start <= col) {
                col = col.max(t.end);
                next += 1;
            }
            let row_span = (cell.row_span as usize).clamp(1, rows.len() - r);
            let col_span = cell.col_span.max(1) as usize;
            let end = col.saturating_add(col_span);
            if row_span > 1 {
                opened.push((r + row_span, col..end));
            }
            slots.push(Slot {
                cell,
                col,
                row_span,
                col_span,
            });
            cols = cols.max(end);
            col = end;
        }
        if !opened.is_empty() {
            spanning.append(&mut opened);
            spanning.sort_by_key(|(_, t)| t.start);
        }
        f(row, &slots);
    }
    (rows.len(), cols)
}

/// Places the table's cells on its grid and keeps the rows with content on `page`; `None` when
/// no row has.
fn place(table: &StructElement, page: usize, sequences: &Sequences) -> Option<Part> {
    let mut cells = Vec::new();
    let mut ranges = Vec::new();
    let mut r = 0;
    let (rows, cols) = tagged_grid(table, |_, slots| {
        let first = cells.len();
        let mut here = false;
        for s in slots {
            any_sequence(s.cell, page, sequences, &mut |s| {
                ranges.extend_from_slice(s);
                false
            });
            here |= !ranges.is_empty();
            cells.push(RawCell {
                row: r,
                col: s.col,
                row_span: s.row_span,
                col_span: s.col_span,
                header: s.cell.standard == "TH",
                glyphs: merge(&mut ranges),
            });
        }
        if !here {
            cells.truncate(first);
        }
        r += 1;
    });
    (!cells.is_empty()).then_some(Part { rows, cols, cells })
}

fn merge(ranges: &mut Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_unstable_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges.drain(..) {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Union of the boxes of a cell's visible glyphs with finite corners, in display space.
fn cell_box(content: &PageContent, display: &Matrix, glyphs: &[Range<usize>]) -> Option<Rect> {
    glyphs
        .iter()
        .flat_map(Range::clone)
        .map_while(|g| content.glyphs.get(g))
        .filter(|g| !g.hidden)
        .map(|g| display.transform_rect(g.bbox))
        .filter(finite)
        .reduce(|a, b| union(&a, &b))
}
