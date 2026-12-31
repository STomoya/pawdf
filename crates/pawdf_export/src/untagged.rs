//! A page without usable tags: blocks from layout analysis.

use pawdf_layout::pdfminer::Params;
use pawdf_layout::table::{self, RuledParams};
use pawdf_reader::{Diagnostic, Page, PageContent};

use crate::Error;
use crate::draft::{self, Draft, Item, Kind};
use crate::headings;
use crate::tree::{Cell, Node, Table};

pub(crate) fn draft(
    mut content: PageContent,
    page: &Page,
    params: &Params,
) -> Result<Draft, Error> {
    let mut diagnostics = std::mem::take(&mut content.diagnostics);
    draft::apply_actual_text(&mut content);
    let sizes = draft::sizes(&content);
    let fonts = headings::bold_fonts(&content);
    let italics = headings::italic_fonts(&content);
    let shown = || content.glyphs.iter().filter(|g| !g.hidden);
    let (_, bold) = draft::count_bold(shown(), &fonts);
    let (_, italic) = draft::count_bold(shown(), &italics);
    let mut new = ruled_tables(&mut content, page, params, &mut diagnostics)?;
    let (mut items, wide) = draft::text_items(
        &content,
        page,
        params,
        Some((&fonts, &italics)),
        &mut diagnostics,
    )?;
    new.extend(draft::loose_images(&content, page, &[]));
    draft::insert(&mut items, new);
    Ok(Draft {
        items,
        height: draft::height(page),
        tagged: false,
        sizes,
        wide,
        bold,
        italic,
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
    let all = found.tables.iter().flat_map(|t| &t.cells);
    let all: Vec<_> = all.map(|c| &c.layout).collect();
    let mut texts = draft::cell_texts(&all, content, page, params, diagnostics)?.into_iter();
    let mut items = Vec::new();
    for t in found.tables {
        let texts: Vec<String> = texts.by_ref().take(t.cells.len()).collect();
        let glyphs = t.cells.iter().flat_map(|c| draft::layout_glyphs(&c.layout));
        let glyphs: Vec<usize> = glyphs.collect();
        if texts.iter().all(String::is_empty) {
            continue;
        }
        let mut cells = Vec::new();
        for (c, text) in t.cells.into_iter().zip(texts) {
            cells.push(Cell {
                row: c.row,
                col: c.col,
                row_span: c.row_span,
                col_span: c.col_span,
                header: false,
                text,
            });
            draft::add_diagnostics(diagnostics, c.layout.diagnostics);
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
            ends: None,
        });
    }
    Ok(items)
}
