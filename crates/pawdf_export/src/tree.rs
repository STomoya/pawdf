//! The document tree both writers walk.

use std::sync::Arc;

use pawdf_reader::{Diagnostic, Rect};

/// One exported page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageExport {
    /// The page's content in reading order.
    pub nodes: Vec<Node>,
    /// The headings open where the page starts, outermost first: level and text. A heading closes
    /// those of its level and deeper. Headings inside lists do not count. Always empty from
    /// [`page`](crate::page), which knows no other page.
    pub path: Vec<(u8, Arc<str>)>,
    /// What the page before has of the paragraph this page starts with, when the page break cut it.
    /// It goes right before that paragraph's text, so it lacks the hyphen of a broken word. A copy:
    /// the text stays on the page before, where footnotes or a table can follow it. Plain, for
    /// [`html_start`](crate::html_start) or [`markdown_start`](crate::markdown_start). Empty when
    /// the page starts with anything else, and always from [`page`](crate::page).
    pub continues: String,
    /// Text dropped as a running header, footer or page number, in page order.
    pub removed: Vec<String>,
    /// Recoveries made while reading and analyzing the page.
    pub diagnostics: Vec<Diagnostic>,
}

/// A block of content. Its text is plain Unicode with whitespace collapsed; the writers escape.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A heading.
    Heading {
        /// 1 to 6.
        level: u8,
        /// Its text.
        text: String,
    },
    /// A paragraph.
    Paragraph {
        /// Its text.
        text: String,
    },
    /// A list.
    List {
        /// The first item's number; `None` for a bulleted list.
        start: Option<usize>,
        /// Each item's content, which may hold further lists.
        items: Vec<Vec<Node>>,
    },
    /// A table.
    Table(Table),
    /// Where a picture is; its bytes are not exported.
    Image {
        /// Index into the page's [`PageContent::images`](pawdf_reader::PageContent::images);
        /// `None` for a figure drawn without an image.
        index: Option<usize>,
        /// Its visible part, in display space: the origin is the top-left of the rotated crop
        /// box and y points down, in points.
        bbox: Rect,
        /// Its alternate description, from a tagged PDF.
        alt: Option<String>,
    },
}

/// A table on one page.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Number of rows on this page.
    pub rows: usize,
    /// Number of columns, counting spans.
    pub cols: usize,
    /// Its cells, row by row, then left to right.
    pub cells: Vec<Cell>,
}

/// One table cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// 0-based row on this page.
    pub row: usize,
    /// 0-based column.
    pub col: usize,
    /// Rows it spans.
    pub row_span: usize,
    /// Columns it spans.
    pub col_span: usize,
    /// Whether it is a header cell.
    pub header: bool,
    /// Its text.
    pub text: String,
}
