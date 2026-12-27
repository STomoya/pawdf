//! Route 1: tables from the structure tree of a tagged PDF.

use std::collections::{HashMap, HashSet};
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
/// page. Content that several cells reference is in the first of them, in tree order; the cells
/// of nested tables count apart from those of the tables around them.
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
        find_tables(e, 0, &mut tables);
    }
    let mut unclaimed: Vec<Unclaimed> = Vec::new();
    let mut kept = Vec::new();
    for (depth, t) in tables {
        if !on_page(t, page, &sequences) {
            continue;
        }
        if unclaimed.len() <= depth {
            unclaimed.resize_with(depth + 1, Unclaimed::default);
        }
        let p = place(
            t,
            page,
            &sequences,
            content.glyphs.len(),
            &mut unclaimed[depth],
        );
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
        .iter_mut()
        .flat_map(|(p, _, _)| p.cells.iter_mut())
        .map(|c| std::mem::take(&mut c.glyphs))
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

/// Every `Table` element at or under `e`, in tree order, and how many are around it. Recursion is
/// bounded by the reader's depth limit.
fn find_tables<'a>(e: &'a StructElement, depth: usize, out: &mut Vec<(usize, &'a StructElement)>) {
    let is_table = e.standard == "Table";
    if is_table {
        out.push((depth, e));
    }
    for k in elements(e) {
        find_tables(k, depth + usize::from(is_table), out);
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

/// Calls `f` with the key and the glyph ranges of each sequence under `e` on `page`, in tree
/// order, until it returns true; whether it did.
fn any_sequence(
    e: &StructElement,
    page: usize,
    sequences: &Sequences,
    f: &mut impl FnMut(Key, &[Range<usize>]) -> bool,
) -> bool {
    e.children.iter().any(|k| match k {
        StructKid::Element(e) => any_sequence(e, page, sequences, f),
        StructKid::MarkedContent(m) => {
            let key = (m.stream.map(|r| r.num), m.mcid);
            m.page == Some(page) && sequences.get(&key).is_some_and(|s| f(key, s))
        }
        StructKid::Object(_) => false,
    })
}

/// Whether any cell of the table has content on `page`, without allocating.
fn on_page(table: &StructElement, page: usize, sequences: &Sequences) -> bool {
    rows(table)
        .flat_map(row_cells)
        .any(|c| any_sequence(c, page, sequences, &mut |_, _| true))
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
    /// Glyph indices, each once.
    glyphs: Vec<usize>,
}

/// `(stream object number, MCID)` of a marked-content sequence. Generations are ignored, as
/// `File::resolve` does.
type Key = (Option<u32>, u32);

/// Glyph ranges of the marked-content sequences on a page.
type Sequences = HashMap<Key, Vec<Range<usize>>>;

/// The content that no cell has yet, so that a small file cannot repeat it without bound.
#[derive(Default)]
struct Unclaimed {
    /// Spares each cell a pass over the ranges of a sequence that is gone.
    claimed: HashSet<Key>,
    /// For each glyph and the end, itself while unclaimed, else a later one to go on from.
    next: Vec<usize>,
}

impl Unclaimed {
    /// Moves what is left of a sequence to `out`, on a page of `count` glyphs.
    fn claim(&mut self, key: Key, ranges: &[Range<usize>], count: usize, out: &mut Vec<usize>) {
        if !self.claimed.insert(key) {
            return;
        }
        if self.next.is_empty() {
            self.next = (0..=count).collect();
        }
        for r in ranges {
            let mut at = self.first(r.start.min(count));
            while at < r.end.min(count) {
                out.push(at);
                self.next[at] = at + 1;
                at = self.first(at + 1);
            }
        }
    }

    /// The first unclaimed glyph from `at` on, or the end.
    fn first(&mut self, at: usize) -> usize {
        let mut found = at;
        while self.next[found] != found {
            found = self.next[found];
        }
        let mut at = at;
        while self.next[at] != at {
            at = std::mem::replace(&mut self.next[at], found);
        }
        found
    }
}

/// A cell's place on its table's grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// 0-based column.
    pub col: usize,
    /// Rows it spans, within the table.
    pub row_span: usize,
    /// Columns it spans.
    pub col_span: usize,
}

/// Calls `f` with each `TR` of a `Table` element, on any page, and the places of its `TH` and `TD`
/// children in order.
/// Returns the number of rows and columns. Rows and columns are counted as for [`tagged`].
pub fn tagged_grid<'a>(
    table: &'a StructElement,
    mut f: impl FnMut(&'a StructElement, &[Slot]),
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

/// Places the table's cells on its grid and keeps the rows with content on `page`, which has
/// `count` glyphs.
fn place(
    table: &StructElement,
    page: usize,
    sequences: &Sequences,
    count: usize,
    unclaimed: &mut Unclaimed,
) -> Part {
    let mut cells = Vec::new();
    let mut r = 0;
    let (rows, cols) = tagged_grid(table, |row, slots| {
        let first = cells.len();
        let mut here = false;
        for (cell, s) in row_cells(row).zip(slots) {
            let mut glyphs = Vec::new();
            any_sequence(cell, page, sequences, &mut |key, ranges| {
                here = true;
                unclaimed.claim(key, ranges, count, &mut glyphs);
                false
            });
            cells.push(RawCell {
                row: r,
                col: s.col,
                row_span: s.row_span,
                col_span: s.col_span,
                header: cell.standard == "TH",
                glyphs,
            });
        }
        if !here {
            cells.truncate(first);
        }
        r += 1;
    });
    Part { rows, cols, cells }
}

/// Union of the boxes of a cell's visible glyphs with finite corners, in display space.
fn cell_box(content: &PageContent, display: &Matrix, glyphs: &[usize]) -> Option<Rect> {
    glyphs
        .iter()
        .filter_map(|g| content.glyphs.get(*g))
        .filter(|g| !g.hidden)
        .map(|g| display.transform_rect(g.bbox))
        .filter(finite)
        .reduce(|a, b| union(&a, &b))
}
