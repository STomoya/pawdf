//! A page without usable tags: blocks from layout analysis.

use pawdf_layout::pdfminer::Params;
use pawdf_reader::{Page, PageContent};

use crate::Error;
use crate::draft::{self, Draft};

pub(crate) fn draft(
    mut content: PageContent,
    page: &Page,
    params: &Params,
) -> Result<Draft, Error> {
    let mut diagnostics = std::mem::take(&mut content.diagnostics);
    draft::apply_actual_text(&mut content);
    let sizes = draft::sizes(&content);
    let items = draft::text_items(&content, page, params, &mut diagnostics)?;
    Ok(Draft {
        items,
        height: draft::height(page),
        tagged: false,
        sizes,
        diagnostics,
    })
}
