//! A page without usable tags: blocks from layout analysis.

use pawdf_layout::pdfminer::Params;
use pawdf_layout::table::{self, RuledParams};
use pawdf_reader::{Diagnostic, Page, PageContent};

use crate::Error;
use crate::draft::{self, Draft, Item, Kind};
use crate::tree::{Cell, Node, Table};

pub(crate) fn draft(
    mut content: PageContent,
    page: &Page,
    params: &Params,
) -> Result<Draft, Error> {
    let mut diagnostics = std::mem::take(&mut content.diagnostics);
    draft::apply_actual_text(&mut content);
    let sizes = draft::sizes(&content);
    let mut new = ruled_tables(&mut content, page, params, &mut diagnostics)?;
    let mut items = draft::text_items(&content, page, params, &mut diagnostics)?;
    new.extend(draft::loose_images(&content, page, &[]));
    draft::insert(&mut items, new);
    Ok(Draft {
        items,
        height: draft::height(page),
        tagged: false,
        sizes,
        diagnostics,
    })
}

/// The page's ruled tables. Hides their glyphs, so that the rest of the page is grouped without
/// them and a glyph between cells is not lost.
fn ruled_tables(
    content: &mut PageContent,
    page: &Page,
    params: &Params,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Item>, Error> {
    let found = table::ruled(
        content,
        page.media_box(),
        page.rotate(),
        &page.display_matrix(),
        None,
        &RuledParams::default(),
        params,
    )?;
    draft::add_diagnostics(diagnostics, found.diagnostics);
    let mut items = Vec::new();
    for t in found.tables {
        let mut glyphs = Vec::new();
        let mut cells = Vec::new();
        for c in t.cells {
            let lines = c.layout.blocks.iter().flat_map(|b| &b.lines);
            glyphs.extend(lines.flat_map(|l| &l.glyphs).copied());
            cells.push(Cell {
                row: c.row,
                col: c.col,
                row_span: c.row_span,
                col_span: c.col_span,
                header: false,
                text: draft::cell_text(&c.layout),
            });
            draft::add_diagnostics(diagnostics, c.layout.diagnostics);
        }
        // A frame or a chart's axes also cross; plain paragraphs lose less than a false table.
        let real = t.rows >= 2 && t.cols >= 2 && cells.iter().any(|c| !c.text.is_empty());
        let taken = |g: &usize| content.glyphs.get(*g).is_none_or(|g| g.hidden);
        if !real || glyphs.iter().any(taken) {
            continue;
        }
        for g in glyphs {
            if let Some(g) = content.glyphs.get_mut(g) {
                g.hidden = true;
            }
        }
        items.push(Item {
            bbox: Some(t.bbox),
            kind: Kind::Node(Node::Table(Table {
                rows: t.rows,
                cols: t.cols,
                cells,
            })),
        });
    }
    Ok(items)
}
