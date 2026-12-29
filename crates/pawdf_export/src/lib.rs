//! Export to HTML and Markdown, for feeding text to other programs such as a search index.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod cut;
mod draft;
mod headings;
mod html;
mod markdown;
mod running;
mod tagged;
mod text;
mod tree;
mod untagged;
mod wrap;

use std::fmt;
use std::sync::Arc;

use pawdf_layout::pdfminer::Params;
use pawdf_reader::{Document, Page};

use draft::Draft;
use headings::Headings;
use tagged::Tree;

pub use html::{html, html_start};
pub use markdown::{markdown, markdown_start};
pub use tree::{Cell, Node, PageExport, Table};

/// Settings for [`page`] and [`document`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options {
    /// How glyphs are grouped into lines and blocks. [`Params::rejoin`] is always on here.
    pub params: Params,
}

/// An export error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A page could not be read.
    Reader(pawdf_reader::Error),
    /// Layout analysis refused its settings.
    Layout(pawdf_layout::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Reader(e) => e.fmt(f),
            Error::Layout(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Reader(e) => Some(e),
            Error::Layout(e) => Some(e),
        }
    }
}

impl From<pawdf_reader::Error> for Error {
    fn from(e: pawdf_reader::Error) -> Self {
        Error::Reader(e)
    }
}

impl From<pawdf_layout::Error> for Error {
    fn from(e: pawdf_layout::Error) -> Self {
        Error::Layout(e)
    }
}

/// Exports every page. On untagged pages, lines that repeat at the same place at the top or
/// bottom of the pages and page numbers go to [`PageExport::removed`], large text stays, and the
/// levels of headings come from the section numbers, or without those the sizes, used across the document. Recoveries made reading the structure tree are reported on the first page.
pub fn document(doc: &Document, options: &Options) -> Result<Vec<PageExport>, Error> {
    options.params.validate()?;
    let tree = Tree::new(doc.structure_tree());
    let mut drafts = Vec::with_capacity(doc.page_count());
    for i in 0..doc.page_count() {
        drafts.push(draft(&doc.page(i)?, &tree, options)?);
    }
    if let Some(first) = drafts.first_mut() {
        first.diagnostics.splice(0..0, tree.tree.diagnostics);
    }
    let removed = running::remove(&mut drafts);
    let headings = Headings::new(&mut drafts);
    let halves = cut::first_halves(&drafts, &headings);
    // Shared by the pages, as one long heading can stay open over all of them.
    let mut open: Vec<(u8, Arc<str>)> = Vec::new();
    let pages = drafts.into_iter().zip(removed).zip(halves);
    Ok(pages
        .map(|((d, removed), continues)| {
            let page = d.finish(&headings);
            let path = open.clone();
            for node in &page.nodes {
                if let Node::Heading { level, text } = node {
                    open.retain(|(l, _)| l < level);
                    open.push((*level, text.as_str().into()));
                }
            }
            PageExport {
                path,
                continues,
                removed,
                ..page
            }
        })
        .collect())
}

/// Exports one page. The levels of headings come from this page alone, and running headers and
/// footers stay in. The document's structure tree is read on every call, so use [`document`]
/// for many pages.
pub fn page(page: &Page, options: &Options) -> Result<PageExport, Error> {
    options.params.validate()?;
    let tree = Tree::new(page.document().structure_tree());
    let mut draft = draft(page, &tree, options)?;
    draft.diagnostics.splice(0..0, tree.tree.diagnostics);
    let headings = Headings::new(std::slice::from_mut(&mut draft));
    Ok(draft.finish(&headings))
}

fn draft(page: &Page, tree: &Tree, options: &Options) -> Result<Draft, Error> {
    let params = Params {
        rejoin: true,
        ..options.params.clone()
    };
    let mut content = page.content();
    match tagged::draft(&mut content, tree, page, &params)? {
        Some(draft) => Ok(draft),
        None => untagged::draft(content, page, &params),
    }
}
