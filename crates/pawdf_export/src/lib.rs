//! Export to HTML and Markdown, for feeding text to other programs such as a search index.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod html;
mod text;
mod tree;

pub use html::html;
pub use tree::{Cell, Node, PageExport, Table};
