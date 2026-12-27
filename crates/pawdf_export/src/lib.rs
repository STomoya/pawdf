//! Export to HTML and Markdown, for feeding text to other programs such as a search index.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod draft;
mod html;
mod markdown;
mod tagged;
mod text;
mod tree;
mod untagged;

use std::fmt;

use pawdf_layout::pdfminer::Params;
use pawdf_reader::{Page, StructTree};

use draft::{Draft, Headings};

pub use html::html;
pub use markdown::markdown;
pub use tree::{Cell, Node, PageExport, Table};

/// Settings for [`page`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options {
    /// How glyphs are grouped into lines and blocks.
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

/// Exports one page. Headings are ranked by the sizes on this page alone, and running headers
/// and footers stay in.
pub fn page(page: &Page, options: &Options) -> Result<PageExport, Error> {
    let tree = page.document().structure_tree();
    let mut draft = draft(page, &tree, options)?;
    draft.diagnostics.splice(0..0, tree.diagnostics);
    let headings = Headings::new(std::slice::from_ref(&draft));
    Ok(draft.finish(&headings))
}

fn draft(page: &Page, tree: &StructTree, options: &Options) -> Result<Draft, Error> {
    let mut content = page.content();
    match tagged::draft(&mut content, tree, page, &options.params)? {
        Some(draft) => Ok(draft),
        None => untagged::draft(content, page, &options.params),
    }
}
