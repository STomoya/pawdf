//! Export to HTML and Markdown, for feeding text to other programs such as a search index.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod html;
mod markdown;
mod text;
mod tree;

pub use html::html;
pub use markdown::markdown;
pub use tree::{Cell, Node, PageExport, Table};
