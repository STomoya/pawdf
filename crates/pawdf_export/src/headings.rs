//! Which text of an untagged page is a heading, and at which level.

use std::collections::BTreeSet;

use crate::draft::{Draft, Kind, body};

/// A block with more lines than this is never a heading.
const HEADING_LINES: usize = 3;
/// How much larger than the body text a heading is.
pub(crate) const HEADING_SCALE: f64 = 1.2;
/// Fewer letters and digits than this are a drop cap or a stray symbol, not a heading.
const HEADING_CHARS: usize = 2;

/// Whether text of this size can be a heading over `body` text.
pub(crate) fn is_large(size: u32, body: u32) -> bool {
    size > 0 && f64::from(size) >= HEADING_SCALE * f64::from(body)
}

/// Which text is a heading, from the sizes used across a set of pages.
pub(crate) struct Headings {
    /// The size of most characters.
    body: u32,
    /// The sizes of headings, largest first.
    ranks: Vec<u32>,
}

impl Headings {
    pub(crate) fn new(drafts: &[Draft]) -> Self {
        let body = body(drafts);
        let items = drafts.iter().flat_map(|d| &d.items);
        let found: BTreeSet<u32> = items.filter_map(|i| heading(&i.kind, body)).collect();
        Headings {
            body,
            ranks: found.into_iter().rev().collect(),
        }
    }

    pub(crate) fn level(&self, kind: &Kind) -> Option<u8> {
        let size = heading(kind, self.body)?;
        let rank = self.ranks.iter().take(5).position(|r| *r == size);
        Some(rank.unwrap_or(5) as u8 + 1)
    }
}

/// The size of text that is a heading over `body` text.
fn heading(kind: &Kind, body: u32) -> Option<u32> {
    let Kind::Text { text, lines, size } = kind else {
        return None;
    };
    (*lines <= HEADING_LINES && is_large(*size, body) && has_word(text)).then_some(*size)
}

pub(crate) fn has_word(text: &str) -> bool {
    let chars = text.chars().filter(|c| c.is_alphanumeric());
    chars.take(HEADING_CHARS).count() == HEADING_CHARS
}
