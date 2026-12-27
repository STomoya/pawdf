//! Which text of an untagged page is a heading, and at which level.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use pawdf_reader::{PageContent, Rect};

use crate::draft::{Draft, Item, Kind, body, union};
use crate::text::{is_roman, join_lines};

/// A block with more lines than this is never a heading.
const HEADING_LINES: usize = 3;
/// How much larger than the body text a heading is, unless it is bold.
const HEADING_SCALE: f64 = 1.2;
/// The least size of a bold heading, as a share of the body text's. Sizes are rounded.
const BOLD_SCALE: f64 = 0.95;
/// Fewer letters and digits than this are a drop cap or a stray symbol, not a heading.
const HEADING_CHARS: usize = 2;
/// How far a title is from its section number, in font sizes. Columns are further apart.
const TITLE_GAP: f64 = 4.;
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
        // `28.4` is a table's value, but `7.4.10` waits for its title.
        let is_heading = || has_letters(text) || number_depth(text.trim()).is_some_and(|d| d > 2);
        if is_large(size, body) && has_word(text) {
            Style::Large(size)
        } else if bold && is_bold_size(size, body) && is_heading() {
            Style::Bold(size)
        } else {
            Style::Plain
        }
    }

    /// Whether a line of this style and the `next`, showing `text`, can be parts of one text.
    pub(crate) fn continues(&self, next: &Style, text: &str) -> bool {
        match (self, next) {
            (Style::Plain, Style::Plain) => true,
            // The next of two stacked headings.
            _ if section_depth(text).is_some() => false,
            (Style::Large(a), Style::Large(b)) => !is_large(*a.max(b), *a.min(b)),
            _ => self == next,
        }
    }
}

/// How a heading is set: its size, and whether it is bold.
type Look = (u32, bool);

/// Which text is a heading, from the text used across a set of pages.
pub(crate) struct Headings {
    /// The size of most characters.
    body: u32,
    /// Whether bold sets text apart: most characters are not.
    bold: bool,
    /// The level of each look: from the section numbers of headings set like it, or in a document
    /// without any, its rank.
    levels: BTreeMap<Look, usize>,
}

impl Headings {
    pub(crate) fn new(drafts: &[Draft]) -> Self {
        let all: usize = drafts.iter().flat_map(|d| d.sizes.values()).sum();
        let mut new = Headings {
            body: body(drafts),
            bold: 2 * drafts.iter().map(|d| d.bold).sum::<usize>() <= all,
            levels: BTreeMap::new(),
        };
        let mut looks = BTreeSet::new();
        let mut depths: BTreeMap<Look, BTreeMap<usize, usize>> = BTreeMap::new();
        for item in drafts.iter().flat_map(|d| &d.items) {
            if let Some((text, look)) = new.heading(&item.kind) {
                looks.insert(look);
                if let Some(depth) = section_depth(text) {
                    *depths.entry(look).or_default().entry(depth).or_default() += 1;
                }
            }
        }
        let common = depths.iter().filter_map(|(look, depths)| {
            let most = depths.iter().max_by_key(|(d, n)| (**n, Reverse(**d)));
            most.map(|(depth, _)| (*look, *depth))
        });
        new.levels = common.collect();
        if new.levels.is_empty() {
            new.levels = looks.into_iter().rev().zip(1..).collect();
        }
        new
    }

    pub(crate) fn level(&self, kind: &Kind) -> Option<u8> {
        let (text, look) = self.heading(kind)?;
        let level = section_depth(text).or_else(|| self.levels.get(&look).copied());
        let level = level.unwrap_or_else(|| {
            let larger = self.levels.iter().filter(|((size, _), _)| *size >= look.0);
            larger.map(|(_, level)| *level).max().unwrap_or(0) + 1
        });
        Some(level.min(6) as u8)
    }

    /// The text and the look of a heading.
    fn heading<'a>(&self, kind: &'a Kind) -> Option<(&'a str, Look)> {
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
        let is_heading = *lines <= HEADING_LINES && stands_out && has_word(text);
        is_heading.then_some((text.as_str(), (*size, *bold)))
    }
}

fn has_word(text: &str) -> bool {
    let chars = text.chars().filter(|c| c.is_alphanumeric());
    chars.take(HEADING_CHARS).count() == HEADING_CHARS
}

/// Whether bold text of the body's size reads like a heading, and not like a table's value, a
/// caption or a line of a table of contents.
fn is_bold_heading(text: &str) -> bool {
    has_letters(text) && !is_caption(text) && !has_leader(text)
}

fn has_letters(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic());
    letters.take(HEADING_CHARS).count() == HEADING_CHARS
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

/// How many parts a section number has: `3.2.1`, `4.`, `A.1` or `A.`.
fn number_depth(s: &str) -> Option<usize> {
    let bare = s.strip_suffix('.').unwrap_or(s);
    let mut depth = 0;
    for part in bare.split('.') {
        // A longer one is a year.
        let digits = (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        let letter = depth == 0 && part.len() == 1 && part.bytes().all(|b| b.is_ascii_uppercase());
        if !digits && !letter {
            return None;
        }
        depth += 1;
    }
    // A letter alone is a word.
    (s.contains('.') || s.starts_with(|c: char| c.is_ascii_digit())).then_some(depth)
}

/// The depth of the section number that `text` starts with.
fn section_depth(text: &str) -> Option<usize> {
    let (number, title) = text.split_once(char::is_whitespace)?;
    number_depth(number).filter(|_| !title.trim().is_empty())
}

/// An item that stands out from the body text.
struct Mark<'a> {
    text: &'a str,
    lines: usize,
    size: u32,
    bold: bool,
    bbox: Rect,
}

impl Mark<'_> {
    fn new(item: &Item, body: u32) -> Option<Mark<'_>> {
        let Kind::Text {
            text,
            lines,
            size,
            bold,
        } = &item.kind
        else {
            return None;
        };
        let stands_out = is_large(*size, body) || *bold && is_bold_size(*size, body);
        Some(Mark {
            text,
            lines: *lines,
            size: *size,
            bold: *bold,
            bbox: item.bbox.filter(|_| stands_out)?,
        })
    }

    fn points(&self) -> f64 {
        f64::from(self.size) / 2.
    }

    fn is_numbered(&self) -> bool {
        number_depth(self.text).is_some() || section_depth(self.text).is_some()
    }

    /// Whether `next`, without a number, could be a part of the same heading.
    fn takes(&self, next: &Mark) -> bool {
        (self.size, self.bold) == (next.size, next.bold)
            && self.lines + next.lines <= HEADING_LINES + usize::from(self.is_label())
    }

    fn is_label(&self) -> bool {
        number_depth(self.text).is_some()
    }

    /// Whether `title`, on the row of this number, goes with it.
    fn is_beside(&self, title: &Mark) -> bool {
        let gap = title.bbox.x0 - self.bbox.x1;
        title.bbox.x0 > self.bbox.x0 && gap <= TITLE_GAP * self.points() && self.takes(title)
    }

    /// Whether `next`, on the row below, goes on with this numbered title: past its number.
    fn is_above(&self, next: &Mark) -> bool {
        next.bbox.x0 > self.bbox.x0 + self.points() / 2.
            && next.bbox.x0 < self.bbox.x1
            && self.takes(next)
    }
}

/// Joins a section number to its title, and the title to its next lines, where layout analysis
/// took them apart.
pub(crate) fn join_numbers(items: Vec<Item>, body: u32) -> Vec<Item> {
    let mut items: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    let marks = items.iter().enumerate().filter_map(|(i, item)| {
        let mark = Mark::new(item.as_ref()?, body).filter(|m| !m.is_numbered())?;
        Some((mark.bbox.y0, i))
    });
    let mut parts: Vec<(f64, usize)> = marks.collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    for at in 0..items.len() {
        while let Some(next) = next_part(&items, &parts, at, body) {
            let part = items.get_mut(next).and_then(Option::take);
            if let (Some(part), Some(Some(whole))) = (part, items.get_mut(at)) {
                append(whole, part);
            }
        }
    }
    items.into_iter().flatten().collect()
}

/// The item that goes on where the numbered item `at` stops, among `parts` by their tops.
fn next_part(
    items: &[Option<Item>],
    parts: &[(f64, usize)],
    at: usize,
    body: u32,
) -> Option<usize> {
    let whole = Mark::new(items.get(at)?.as_ref()?, body).filter(Mark::is_numbered)?;
    let (top, reach) = match whole.is_label() {
        true => (whole.bbox.y0, (whole.bbox.y1 - whole.bbox.y0) / 2.),
        false => (whole.bbox.y1, whole.points() / 2.),
    };
    let from = parts.partition_point(|(y, _)| *y < top - reach);
    let near = parts.iter().skip(from);
    let near = near.take_while(|(y, _)| *y <= top + reach);
    let marks = near.filter_map(|(_, i)| Some((*i, Mark::new(items.get(*i)?.as_ref()?, body)?)));
    let found = marks.filter(|(_, m)| match whole.is_label() {
        true => whole.is_beside(m),
        false => whole.is_above(m),
    });
    let first = found.min_by(|(_, a), (_, b)| a.bbox.x0.total_cmp(&b.bbox.x0));
    first.map(|(i, _)| i)
}

fn append(whole: &mut Item, part: Item) {
    whole.bbox = whole.bbox.zip(part.bbox).map(|(a, b)| union(a, b));
    let Kind::Text { text, lines, .. } = &mut whole.kind else {
        return;
    };
    if let Kind::Text {
        text: more,
        lines: added,
        ..
    } = part.kind
    {
        // A number is on the first line of its title.
        *lines = match number_depth(text) {
            Some(_) => added,
            None => *lines + added,
        };
        *text = join_lines([text.as_str(), more.as_str()]);
    }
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
    fn section_numbers() {
        for (s, want) in [
            ("3 A", Some(1)),
            ("3. A", Some(1)),
            ("3.2.1 A", Some(3)),
            ("3.2.1. A", Some(3)),
            ("A.1 B", Some(2)),
            ("A. B", Some(1)),
            ("12\u{a0}A", Some(1)),
            ("2026 Report", None),
            ("A dog", None),
            ("3.1", None),
            ("3.1 ", None),
            ("28.4% of", None),
            ("3..1 A", None),
            (". A", None),
            ("AB.1 C", None),
            ("a.1 B", None),
            ("", None),
        ] {
            assert_eq!(section_depth(s), want, "{s}");
        }
        assert_eq!(number_depth("7.6.4.4.10"), Some(5));
        assert_eq!(number_depth("A"), None);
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
