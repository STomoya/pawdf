//! Which text of an untagged page is a heading, and at which level.

use std::collections::BTreeSet;

use pawdf_reader::PageContent;

use crate::draft::{Draft, Item, Kind, body};
use crate::text::is_roman;

/// A block with more lines than this is never a heading.
const HEADING_LINES: usize = 3;
/// How much larger than the body text a heading is, unless it is bold.
const HEADING_SCALE: f64 = 1.2;
/// The least size of a bold heading, as a share of the body text's. Sizes are rounded.
const BOLD_SCALE: f64 = 0.95;
/// Fewer letters and digits than this are a drop cap or a stray symbol, not a heading.
const HEADING_CHARS: usize = 2;
/// This many bold runs on one row are the titles of a table's columns.
const COLUMN_TITLES: usize = 3;
/// This many dots lead to a page number in a table of contents.
const LEADER_DOTS: usize = 4;

/// Whether text of this size can be a heading over `body` text.
pub(crate) fn is_large(size: u32, body: u32) -> bool {
    size > 0 && f64::from(size) >= HEADING_SCALE * f64::from(body)
}

fn is_bold_size(size: u32, body: u32) -> bool {
    size > 0 && f64::from(size) >= BOLD_SCALE * f64::from(body)
}

/// How a line stands out from `body` text.
#[derive(PartialEq)]
pub(crate) enum Style {
    Plain,
    Bold(u32),
    Large(u32),
}

impl Style {
    pub(crate) fn new(text: &str, size: u32, bold: bool, body: u32) -> Self {
        match has_word(text) {
            true if is_large(size, body) => Style::Large(size),
            true if bold && is_bold_size(size, body) => Style::Bold(size),
            _ => Style::Plain,
        }
    }

    /// Whether lines of these styles can be parts of one text.
    pub(crate) fn continues(&self, next: &Style) -> bool {
        match (self, next) {
            (Style::Large(a), Style::Large(b)) => !is_large(*a.max(b), *a.min(b)),
            _ => self == next,
        }
    }
}

/// Which text is a heading, from the text used across a set of pages.
pub(crate) struct Headings {
    /// The size of most characters.
    body: u32,
    /// Whether bold sets text apart: most characters are not.
    bold: bool,
    /// The sizes of headings, largest first.
    ranks: Vec<u32>,
}

impl Headings {
    pub(crate) fn new(drafts: &[Draft]) -> Self {
        let all: usize = drafts.iter().flat_map(|d| d.sizes.values()).sum();
        let mut new = Headings {
            body: body(drafts),
            bold: 2 * drafts.iter().map(|d| d.bold).sum::<usize>() <= all,
            ranks: Vec::new(),
        };
        let items = drafts.iter().flat_map(|d| &d.items);
        let found: BTreeSet<u32> = items.filter_map(|i| new.size(&i.kind)).collect();
        new.ranks = found.into_iter().rev().collect();
        new
    }

    pub(crate) fn level(&self, kind: &Kind) -> Option<u8> {
        let size = self.size(kind)?;
        let rank = self.ranks.iter().take(5).position(|r| *r == size);
        Some(rank.unwrap_or(5) as u8 + 1)
    }

    /// The size of a heading.
    fn size(&self, kind: &Kind) -> Option<u32> {
        let Kind::Text {
            text,
            lines,
            size,
            bold,
        } = kind
        else {
            return None;
        };
        let stands_out = is_large(*size, self.body)
            || self.bold && *bold && is_bold_size(*size, self.body) && is_bold_heading(text);
        (*lines <= HEADING_LINES && stands_out && has_word(text)).then_some(*size)
    }
}

fn has_word(text: &str) -> bool {
    let chars = text.chars().filter(|c| c.is_alphanumeric());
    chars.take(HEADING_CHARS).count() == HEADING_CHARS
}

/// Whether bold text of the body's size reads like a heading, and not like a table's value, a
/// caption or a line of a table of contents.
fn is_bold_heading(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic());
    letters.take(HEADING_CHARS).count() == HEADING_CHARS && !is_caption(text) && !has_leader(text)
}

fn is_caption(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut names = ["table", "figure", "fig", "図", "表"].iter();
    names.any(|name| {
        let Some(rest) = lower.strip_prefix(name) else {
            return false;
        };
        let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
        let rest = rest.strip_prefix("annex ").unwrap_or(rest);
        // `H.1`, the first of annex H.
        let number = rest.trim_start_matches(|c: char| c.is_ascii_lowercase());
        let number = match rest.len() - number.len() {
            0 | 1 => number.strip_prefix('.').unwrap_or(number),
            _ => rest,
        };
        let word = rest.split(|c: char| !c.is_alphanumeric()).next();
        number.starts_with(char::is_numeric) || word.is_some_and(is_roman)
    })
}

fn has_leader(text: &str) -> bool {
    let mut run = 0;
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        run = match c {
            '.' => run + 1,
            '…' => run + 3,
            _ => 0,
        };
        if run >= LEADER_DOTS {
            return true;
        }
    }
    false
}

/// Which of the page's fonts are bold.
pub(crate) fn bold_fonts(content: &PageContent) -> Vec<bool> {
    let fonts = content.fonts.iter();
    fonts.map(|f| is_bold_name(&f.base_font)).collect()
}

/// By name, as `/FontWeight` is often missing and `/StemV` and `/Flags` often wrong.
fn is_bold_name(name: &str) -> bool {
    // A subset's tag (§9.9.2) could spell anything.
    let name = match name.split_once('+') {
        Some((tag, name)) if tag.len() == 6 => name,
        _ => name,
    };
    let lower = name.to_ascii_lowercase();
    // `Medium`, `Academico` and `Blackadder` are not bold.
    let word = |w: &str| {
        let mut ends = lower.match_indices(w).map(|(i, _)| i + w.len());
        ends.any(|end| !lower_at(name, end))
    };
    ["bold", "cmbx", "-w6", "-w7", "-w8", "-w9"]
        .iter()
        .any(|w| lower.contains(w))
        || ["black", "heavy", "demi", "medi"].iter().any(|w| word(w))
}

fn lower_at(name: &str, at: usize) -> bool {
    let rest = name.get(at..).unwrap_or_default();
    rest.starts_with(|c: char| c.is_lowercase())
}

/// Takes the titles of a table's columns for plain text.
pub(crate) fn clear_column_titles(items: &mut [Item]) {
    let row = |i: &Item| match (&i.kind, i.bbox) {
        (Kind::Text { bold: true, .. }, Some(b)) => Some(((b.y0 + b.y1) / 2., (b.y1 - b.y0) / 2.)),
        _ => None,
    };
    let mut middles: Vec<f64> = items.iter().filter_map(row).map(|(y, _)| y).collect();
    middles.sort_by(f64::total_cmp);
    for i in items {
        let Some((y, reach)) = row(i) else { continue };
        let first = middles.partition_point(|m| *m <= y - reach);
        let last = middles.partition_point(|m| *m < y + reach);
        if last.saturating_sub(first) >= COLUMN_TITLES
            && let Kind::Text { bold, .. } = &mut i.kind
        {
            *bold = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_names() {
        for s in [
            "ABCDEF+Arial,Bold",
            "TimesNewRomanPS-BoldItalicMT",
            "RCUMTF+NimbusRomNo9L-Medi",
            "CYUPTR+CMBX10",
            "Roboto-Black",
            "SourceSansPro-Semibold",
            "HiraginoSans-W6",
            "ABCDEF+HiraKakuProN-W6-H",
        ] {
            assert!(is_bold_name(s), "{s}");
        }
        for s in [
            "YuGothic-Medium",
            "HiraginoSans-W3",
            "CMR10",
            "BOLDAA+CMR10",
            "",
            "Helvetica",
        ] {
            assert!(!is_bold_name(s), "{s}");
        }
    }

    #[test]
    fn captions() {
        for s in [
            "Table 5 — Entries",
            "TABLE 5",
            "Figure H.1 Flow",
            "Fig. 3: x",
            "Table Annex L.1 Rules",
            "図1：四半期",
            "表 2 予算",
        ] {
            assert!(is_caption(s), "{s}");
        }
        for s in [
            "Table of contents",
            "Tables 5",
            "Figure drawing",
            "3 Table 5",
            "図書館",
            "Table",
        ] {
            assert!(!is_caption(s), "{s}");
        }
    }
}
