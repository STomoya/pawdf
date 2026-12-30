//! Layout analysis: groups a page's glyphs into blocks, lines and words in reading order.
//!
//! Each algorithm lives in its own module and returns the shared [`Layout`] types. The only
//! algorithm so far is [`pdfminer`], a port of pdfminer.six's layout analysis. [`table`]
//! finds tables and groups each cell's text with it.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod pdfminer;
pub mod table;

use std::fmt;

use pawdf_reader::{Diagnostic, Glyph, Rect, Rotation};

/// The blocks of one page, in reading order.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Layout {
    /// Text blocks in reading order.
    pub blocks: Vec<Block>,
    /// Recoveries made by layout analysis only; reading the page reports its own.
    pub diagnostics: Vec<Diagnostic>,
}

/// A group of neighbouring lines.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Block {
    /// Union of its lines' boxes, in the algorithm's page space.
    pub bbox: Rect,
    /// Direction of its lines.
    pub orientation: Orientation,
    /// Its lines' text joined with `\n`.
    pub text: String,
    /// Lines in reading order.
    pub lines: Vec<Line>,
}

/// One line of text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Line {
    /// Union of its glyphs' boxes, in the algorithm's page space.
    pub bbox: Rect,
    /// Writing direction.
    pub orientation: Orientation,
    /// Its glyphs' text, with a space wherever the algorithm inserted one.
    pub text: String,
    /// Words in order.
    pub words: Vec<Word>,
    /// Indices into [`PageContent::glyphs`](pawdf_reader::PageContent::glyphs) of all its
    /// glyphs, including whitespace glyphs that belong to no word.
    pub glyphs: Vec<usize>,
}

/// A line narrower than this many line heights is a table's cell or a chart's label.
const WIDE: f64 = 10.;

impl Line {
    /// Whether the line is of a text, going by its width, and not a cell or a label.
    pub fn is_wide(&self) -> bool {
        let b = self.bbox;
        b.x1 - b.x0 >= WIDE * (b.y1 - b.y0)
    }
}

/// A run of glyphs between spaces.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Word {
    /// Union of its glyphs' boxes, in the algorithm's page space.
    pub bbox: Rect,
    /// Its glyphs' text, concatenated.
    pub text: String,
    /// Indices into [`PageContent::glyphs`](pawdf_reader::PageContent::glyphs).
    pub glyphs: Vec<usize>,
}

/// Direction of a line or block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Orientation {
    /// Left to right.
    Horizontal,
    /// Top to bottom.
    Vertical,
}

/// A layout error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A setting was out of range or not finite.
    InvalidParam {
        /// The setting's name.
        name: &'static str,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidParam { name } => write!(f, "invalid layout setting `{name}`"),
        }
    }
}

impl std::error::Error for Error {}

/// The page rotation under which the glyph would be upright; `None` when it is slanted. A few
/// degrees, as on a scanned page, do not count.
pub fn upright(g: &Glyph) -> Option<Rotation> {
    let (a, b) = (g.matrix.a, g.matrix.b);
    if a.abs() > 10. * b.abs() {
        Some(if a > 0. { Rotation::R0 } else { Rotation::R180 })
    } else if b.abs() > 10. * a.abs() {
        Some(if b > 0. {
            Rotation::R90
        } else {
            Rotation::R270
        })
    } else {
        None
    }
}
