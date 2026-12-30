//! Which text of an untagged page is a heading, and at which level.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use pawdf_layout::Line;
use pawdf_reader::{PageContent, Rect};

use crate::draft::{Draft, Item, Kind, body, union};
use crate::text::{is_roman, join_lines};

/// A block with more lines than this is never a heading.
pub(crate) const HEADING_LINES: usize = 3;
/// How much larger than the body text a heading is, unless it is bold.
const HEADING_SCALE: f64 = 1.2;
/// The least size of a bold heading, as a share of the body text's. Sizes are rounded.
const BOLD_SCALE: f64 = 0.95;
/// Fewer letters and digits than this are a drop cap or a stray symbol, not a heading.
const HEADING_CHARS: usize = 2;
/// A longer section number is none.
const NUMBER_LENGTH: usize = 40;
/// How far a title is from its section number at most, in font sizes.
const TITLE_GAP: f64 = 4.;
/// How many items are looked at for the rest of a heading.
const MAX_TRIES: usize = 64;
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
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Style {
    Plain,
    Bold(u32),
    /// An italic title.
    Italic(u32),
    Large(u32),
}

impl Style {
    pub(crate) fn new(text: &str, size: u32, bold: bool, italic: bool, body: u32) -> Self {
        // `28.4` is a table's value, but `7.4.10` waits for its title.
        let is_heading = || has_letters(text) || number_depth(text.trim()).is_some_and(|d| d > 2);
        if is_large(size, body) && has_word(text) {
            Style::Large(size)
        } else if bold && is_bold_size(size, body) && is_heading() {
            match italic {
                true => Style::Italic(size),
                false => Style::Bold(size),
            }
        } else {
            Style::Plain
        }
    }
}

/// A line of a block, as it is set.
pub(crate) struct SetLine<'a> {
    pub line: &'a Line,
    pub style: Style,
    /// Its [`title_size`](crate::draft).
    pub size: u32,
    /// Whether all of it is bold, or an italic title.
    pub bold: bool,
    /// Whether all of it is italic, and not bold.
    pub italic: bool,
    /// Whether it starts, and ends, with some bold text and has other text too.
    pub starts_bold: bool,
    pub ends_bold: bool,
}

impl SetLine<'_> {
    /// Whether this and the `next` line can be parts of one text. Stacked headings are told apart
    /// by their numbers if `numbered`.
    pub(crate) fn continues(&self, next: &SetLine, numbered: bool) -> bool {
        match (&self.style, &next.style) {
            (Style::Plain, Style::Plain) => true,
            _ if numbered && section_depth(&next.line.text).is_some() => false,
            (Style::Large(a), Style::Large(b)) => !is_large(*a.max(b), *a.min(b)),
            (a, b) => a == b,
        }
    }

    /// Tells whether the `next` line of the same italic text is of a title: only the first line has
    /// the number, and any line of a sentence can start with one.
    pub(crate) fn lead(&self, next: &mut SetLine) {
        let is_numbered = |l: &SetLine| section_depth(&l.line.text).is_some();
        if !self.italic || !next.italic {
            return;
        }
        match (self.style, next.style) {
            (Style::Italic(size), Style::Plain) if size == next.size && !is_numbered(next) => {
                next.style = self.style;
                next.bold = true;
            }
            (Style::Plain, Style::Italic(size)) if size == self.size && !is_numbered(self) => {
                next.style = Style::Plain;
                next.bold = false;
            }
            // Large on this page, but maybe not in the document.
            (Style::Large(a), Style::Large(b)) if a == b && !is_numbered(self) => {
                next.bold = false;
            }
            _ => {}
        }
    }

    /// Calls [`lead`](Self::lead) on each line of a block for the next one.
    pub(crate) fn lead_all(lines: &mut [SetLine]) {
        for i in 1..lines.len() {
            if let Some([line, next]) = lines.get_mut(i - 1..=i) {
                line.lead(next);
            }
        }
    }

    fn is_bold(&self) -> bool {
        matches!(self.style, Style::Bold(_) | Style::Italic(_))
    }

    pub(crate) fn is_number(&self) -> bool {
        number_depth(self.line.text.trim()).is_some()
    }
}

/// Makes the bold lines of a block plain where they are a part of its text: too many for a
/// heading, or the middle of a sentence.
pub(crate) fn keep_sentences(lines: &mut [SetLine]) {
    // A number above its title goes with it.
    for i in 1..lines.len() {
        if let Some([number, title]) = lines.get_mut(i - 1..=i)
            && title.style == Style::Bold(number.size)
            && number.bold
            && number.is_number()
        {
            number.style = Style::Bold(number.size);
        }
    }
    let mut start = 0;
    while start < lines.len() {
        let rest = lines.get(start..).unwrap_or_default();
        let alike = |l: &&SetLine| l.is_bold() && rest.first().is_some_and(|f| f.style == l.style);
        let run = rest.iter().take_while(alike).count();
        if run > 0 && is_text(lines, start, start + run) {
            for l in lines.iter_mut().skip(start).take(run) {
                l.style = Style::Plain;
                l.bold = false;
            }
        }
        start += run.max(1);
    }
}

/// Whether the bold lines from `start` to `end` are a part of the text around them.
fn is_text(lines: &[SetLine], start: usize, end: usize) -> bool {
    if end - start > HEADING_LINES {
        return true;
    }
    let Some(before) = start.checked_sub(1).and_then(|i| lines.get(i)) else {
        return false;
    };
    let text = before.line.text.trim_end();
    if before.ends_bold || text.ends_with(['-', '\u{ad}', '\u{2010}']) {
        return true;
    }
    let numbered =
        |l: &SetLine| !l.italic && (l.is_number() || section_depth(&l.line.text).is_some());
    if lines.get(start).is_some_and(numbered) {
        return false;
    }
    let after = lines.get(end).filter(|l| !l.is_bold());
    after.is_some_and(|after| {
        let mut text = after.line.text.trim_start().chars();
        after.starts_bold || text.next().is_some_and(char::is_lowercase)
    })
}

/// How a heading is set: its size, whether it is bold, and whether it is no italic title.
type Look = (u32, bool, bool);

/// The text that headings stand out from.
#[derive(Clone, Copy)]
struct Body {
    /// See [`body`].
    size: u32,
    /// Whether bold sets text apart: most characters are not.
    bold: bool,
    /// As `bold`, for italics.
    italic: bool,
}

impl Body {
    fn is_bold_apart(&self, size: u32, bold: bool, italic: bool) -> bool {
        let apart = if italic { self.italic } else { self.bold };
        apart && bold && !is_large(size, self.size) && is_bold_size(size, self.size)
    }
}

/// Which text is a heading, from the text used across a set of pages.
pub(crate) struct Headings {
    body: Body,
    /// Whether section numbers give the levels.
    numbered: bool,
    /// The level of a look: the depth that most section numbers of headings set like it have, or
    /// in a document without those, its rank. One without an entry is below the larger ones.
    levels: BTreeMap<Look, usize>,
}

impl Headings {
    /// Joins the headings that layout analysis took apart, too.
    pub(crate) fn new(drafts: &mut [Draft]) -> Self {
        let all: usize = drafts.iter().flat_map(|d| d.sizes.values()).sum();
        let mut new = Headings {
            body: Body {
                size: body(drafts),
                bold: 2 * drafts.iter().map(|d| d.bold).sum::<usize>() <= all,
                italic: 2 * drafts.iter().map(|d| d.italic).sum::<usize>() <= all,
            },
            numbered: false,
            levels: BTreeMap::new(),
        };
        for d in drafts.iter_mut().filter(|d| !d.tagged) {
            d.items = join_numbers(std::mem::take(&mut d.items), new.body);
            clear_column_titles(&mut d.items, new.body);
        }
        let items = drafts.iter().flat_map(|d| &d.items);
        let headings = items.filter_map(|i| new.heading(&i.kind));
        let headings: Vec<_> = headings
            .map(|(s, look)| (section_number(s), look))
            .collect();
        if !is_scheme(&headings, drafts.len() == 1) {
            let looks: BTreeSet<Look> = headings.into_iter().map(|(_, look)| look).collect();
            new.levels = looks.into_iter().rev().zip(1..).collect();
            return new;
        }
        new.numbered = true;
        // Of each look, how many headings there are, and how many have a number of each depth.
        let mut looks: BTreeMap<Look, (usize, BTreeMap<usize, usize>)> = BTreeMap::new();
        for (number, look) in headings {
            let (all, depths) = looks.entry(look).or_default();
            *all += 1;
            if let Some(number) = number {
                *depths.entry(number.len()).or_default() += 1;
            }
        }
        let mut deepest = 0;
        for (look, (all, depths)) in looks.iter().rev() {
            let most = depths.iter().max_by_key(|(d, n)| (**n, Reverse(**d)));
            let Some((depth, _)) = most else { continue };
            // A few stray numbers, as on a contents page, would put the look above a larger one.
            let stray = 2 * depths.values().sum::<usize>() < *all;
            if *depth >= deepest || !stray {
                deepest = deepest.max(*depth);
                new.levels.insert(*look, *depth);
            }
        }
        new
    }

    pub(crate) fn level(&self, kind: &Kind) -> Option<u8> {
        let (text, look) = self.heading(kind)?;
        let depth = section_depth(text).filter(|_| self.numbered);
        let level = depth.or_else(|| self.levels.get(&look).copied());
        let level = level.unwrap_or_else(|| {
            let larger = self.levels.iter().filter(|(l, _)| **l > look);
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
            italic,
            ..
        } = kind
        else {
            return None;
        };
        let stands_out = is_large(*size, self.body.size)
            || self.body.is_bold_apart(*size, *bold, *italic) && is_bold_heading(text);
        let is_heading = *lines <= HEADING_LINES && stands_out && has_word(text);
        // Large text is a heading without being a title in italics.
        let is_title = *bold && *italic;
        let bold = *bold && !(is_title && is_large(*size, self.body.size));
        is_heading.then_some((text.as_str(), (*size, bold, !(bold && is_title))))
    }
}

/// Whether the numbers that headings start with are those of sections, and not of steps or
/// measures (`2.4 GHz`).
fn is_scheme(headings: &[(Option<Vec<u32>>, Look)], one_page: bool) -> bool {
    let mut sections: BTreeMap<u32, BTreeSet<&[u32]>> = BTreeMap::new();
    for number in headings.iter().filter_map(|(n, _)| n.as_deref()) {
        if let [first, _, ..] = number {
            sections.entry(*first).or_default().insert(number);
        }
    }
    // The other sections can be on other pages.
    let enough = if one_page { 1 } else { 2 };
    if sections.values().any(|s| s.len() >= enough) {
        return true;
    }
    // Steps start again, or have the titles of later sections after them.
    let numbered = headings.iter().filter(|(n, _)| n.is_some());
    let top = numbered.clone().map(|(_, look)| look).max();
    let numbers: Vec<_> = numbered.map(|(n, _)| n).collect();
    let mut rest = headings.iter().skip_while(|(n, _)| n.is_none());
    numbers.len() > 1
        && numbers.is_sorted_by(|a, b| a < b)
        && rest.all(|(_, look)| Some(look) <= top)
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

pub(crate) fn has_leader(text: &str) -> bool {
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

/// Which of the page's fonts are italic.
pub(crate) fn italic_fonts(content: &PageContent) -> Vec<bool> {
    let fonts = content.fonts.iter();
    fonts.map(|f| is_italic_name(&f.base_font)).collect()
}

/// A font's name without its subset's tag (§9.9.2), which could spell anything.
fn untagged_name(name: &str) -> &str {
    match name.split_once('+') {
        Some((tag, name)) if tag.len() == 6 => name,
        _ => name,
    }
}

fn is_italic_name(name: &str) -> bool {
    let name = untagged_name(name);
    let lower = name.to_ascii_lowercase();
    // `Digital` is not italic.
    let starts = |w: &str| {
        let mut found = lower.match_indices(w);
        found.any(|(i, _)| i == 0 || !goes_on(name, i))
    };
    ["ital", "obli", "slant"].iter().any(|w| starts(w))
        || ["cmti", "sfti"].iter().any(|w| lower.starts_with(w))
}

/// By name, as `/FontWeight` is often missing and `/StemV` and `/Flags` often wrong.
fn is_bold_name(name: &str) -> bool {
    let name = untagged_name(name);
    let lower = name.to_ascii_lowercase();
    // `Medium`, `Academico` and `Blackadder` are not bold.
    let word = |w: &str| {
        let mut ends = lower.match_indices(w).map(|(i, _)| i + w.len());
        ends.any(|end| !goes_on(name, end))
    };
    ["bold", "cmbx", "-w6", "-w7", "-w8", "-w9"]
        .iter()
        .any(|w| lower.contains(w))
        || ["black", "heavy", "demi", "medi"].iter().any(|w| word(w))
}

/// Whether the word that ends at `at` is only a part of one: the next letter is of the same case.
fn goes_on(name: &str, at: usize) -> bool {
    let name = name.as_bytes();
    let (Some(last), Some(next)) = (at.checked_sub(1).and_then(|i| name.get(i)), name.get(at))
    else {
        return false;
    };
    last.is_ascii_alphabetic()
        && next.is_ascii_alphabetic()
        && last.is_ascii_uppercase() == next.is_ascii_uppercase()
}

/// Whether an italic line is a title and not a caption or a note: `4.1 Title`. A sentence can start
/// with `1.` or `A.`.
pub(crate) fn is_italic_title(text: &str) -> bool {
    text.trim_start().starts_with(|c: char| c.is_ascii_digit())
        && section_depth(text).is_some_and(|d| d > 1)
        && has_letters(text)
}

/// How many parts a section number has.
fn number_depth(s: &str) -> Option<usize> {
    number_parts(s).map(|parts| parts.len())
}

/// The parts of a section number: `3.2.1`, `4.`, `A.1` or `A.`. Letters come after digits.
fn number_parts(s: &str) -> Option<Vec<u32>> {
    if s.len() > NUMBER_LENGTH {
        return None;
    }
    let bare = s.strip_suffix('.').unwrap_or(s);
    let mut parts = Vec::new();
    for part in bare.split('.') {
        parts.push(match part.as_bytes() {
            [letter @ b'A'..=b'Z'] if parts.is_empty() => 1000 + u32::from(*letter),
            // A longer one is a year.
            [_] | [_, _] | [_, _, _] if part.bytes().all(|b| b.is_ascii_digit()) => {
                part.parse().ok()?
            }
            _ => return None,
        });
    }
    // A letter alone is a word.
    (s.contains('.') || s.starts_with(|c: char| c.is_ascii_digit())).then_some(parts)
}

fn section_depth(text: &str) -> Option<usize> {
    section_number(text).map(|parts| parts.len())
}

/// The section number that `text` starts with.
fn section_number(text: &str) -> Option<Vec<u32>> {
    let (number, title) = text.trim_start().split_once(char::is_whitespace)?;
    number_parts(number).filter(|_| !title.trim().is_empty())
}

/// An item that stands out from the body text.
struct Mark<'a> {
    text: &'a str,
    lines: usize,
    size: u32,
    bold: bool,
    italic: bool,
    /// Whether it can be a heading, and not only the next line of an italic one.
    stands_out: bool,
    bbox: Rect,
}

impl Mark<'_> {
    fn new(item: &Item, body: Body) -> Option<Mark<'_>> {
        let Kind::Text {
            text,
            lines,
            size,
            bold,
            italic,
            ..
        } = &item.kind
        else {
            return None;
        };
        let is_large = is_large(*size, body.size);
        let stands_out = is_large || body.is_bold_apart(*size, *bold, *italic);
        let goes_on = body.is_bold_apart(*size, *italic, *italic);
        Some(Mark {
            text,
            lines: *lines,
            size: *size,
            bold: *bold && !(is_large && *italic),
            italic: *italic && !is_large,
            stands_out,
            bbox: item.bbox.filter(|_| stands_out || goes_on)?,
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
        (self.size, self.italic) == (next.size, next.italic)
            && (self.italic || self.bold == next.bold)
            && self.lines + next.lines <= HEADING_LINES + usize::from(self.is_label())
            && !next.is_numbered()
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
fn join_numbers(items: Vec<Item>, body: Body) -> Vec<Item> {
    let mut items: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    let marks = items.iter().enumerate().filter_map(|(i, item)| {
        let mark = Mark::new(item.as_ref()?, body).filter(|m| !m.is_numbered())?;
        Some((mark.bbox.y0, i))
    });
    let mut parts: Vec<(f64, usize)> = marks.collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let edges = left_edges(&items, body);
    for mut at in 0..items.len() {
        while let Some(next) = next_part(&items, &parts, &edges, at, body) {
            let whole = items.get_mut(at).and_then(Option::take);
            let part = items.get_mut(next).and_then(Option::take);
            let (Some(mut whole), Some(part)) = (whole, part) else {
                break;
            };
            // Layout analysis can read a number early, with others in the margin.
            if is_label(&whole) {
                at = next;
            }
            append(&mut whole, part);
            if let Some(place) = items.get_mut(at) {
                *place = Some(whole);
            }
        }
    }
    items.into_iter().flatten().collect()
}

fn is_label(item: &Item) -> bool {
    matches!(&item.kind, Kind::Text { text, .. } if number_depth(text).is_some())
}

/// Where the lines of the body text start, sorted.
fn left_edges(items: &[Option<Item>], body: Body) -> Vec<f64> {
    let texts = items
        .iter()
        .flatten()
        .filter(|i| Mark::new(i, body).is_none_or(|m| !m.stands_out));
    let texts = texts.filter(|i| matches!(&i.kind, Kind::Text { text, .. } if has_letters(text)));
    let mut edges: Vec<f64> = texts.filter_map(|i| Some(i.bbox?.x0)).collect();
    edges.sort_by(f64::total_cmp);
    edges
}

/// The item that goes on where the numbered item `at` stops, among `parts` by their tops.
fn next_part(
    items: &[Option<Item>],
    parts: &[(f64, usize)],
    edges: &[f64],
    at: usize,
    body: Body,
) -> Option<usize> {
    let whole = Mark::new(items.get(at)?.as_ref()?, body)?;
    if !whole.stands_out || !whole.is_numbered() {
        return None;
    }
    let (top, reach) = match whole.is_label() {
        true => (whole.bbox.y0, (whole.bbox.y1 - whole.bbox.y0) / 2.),
        false => (whole.bbox.y1, whole.points() / 2.),
    };
    let from = parts.partition_point(|(y, _)| *y < top - reach);
    // shortcut: 64 items on one row, sort each row by x when real pages have more.
    let near = parts.iter().skip(from).take(MAX_TRIES);
    let near = near.take_while(|(y, _)| *y <= top + reach);
    let marks = near.filter_map(|(_, i)| Some((*i, Mark::new(items.get(*i)?.as_ref()?, body)?)));
    let starts_column = |m: &Mark| {
        let reach = m.points() / 2.;
        let from = edges.partition_point(|x| *x < m.bbox.x0 - reach);
        edges.get(from).is_some_and(|x| *x <= m.bbox.x0 + reach)
    };
    // Else the number is in the margin.
    let in_column = edges.first().is_some_and(|x| *x < whole.bbox.x0);
    let found = marks.filter(|(_, m)| match whole.is_label() {
        // A table's value can end right before a heading of the next column.
        true => whole.is_beside(m) && (!in_column || starts_column(&whole) || !starts_column(m)),
        false => whole.is_above(m),
    });
    let first = found.min_by(|(_, a), (_, b)| a.bbox.x0.total_cmp(&b.bbox.x0));
    first.map(|(i, _)| i)
}

fn append(whole: &mut Item, part: Item) {
    whole.ends = None;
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
fn clear_column_titles(items: &mut [Item], body: Body) {
    let row = |i: &Item| match (&i.kind, i.bbox) {
        (
            Kind::Text {
                text,
                lines,
                size,
                bold,
                italic,
                ..
            },
            Some(b),
        ) if *lines <= HEADING_LINES
            && !italic
            && body.is_bold_apart(*size, *bold, false)
            && has_letters(text) =>
        {
            Some(((b.y0 + b.y1) / 2., (b.y1 - b.y0) / 2.))
        }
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
    fn title_takes_one_number() {
        let item = |x0: f64, text: &str| Item {
            bbox: Some(Rect {
                x0,
                y0: 0.,
                x1: x0 + 5.,
                y1: 10.,
            }),
            ends: None,
            kind: Kind::Text {
                text: text.into(),
                lines: 1,
                size: 20,
                main: 20,
                bold: true,
                italic: false,
            },
        };
        let items = vec![item(20., "2"), item(40., "Results"), item(0., "1")];
        let joined = join_numbers(
            items,
            Body {
                size: 20,
                bold: true,
                italic: true,
            },
        );
        let texts = joined.iter().map(|i| match &i.kind {
            Kind::Text { text, .. } => text.as_str(),
            Kind::Node(_) => "",
        });
        assert_eq!(texts.collect::<Vec<_>>(), ["2 Results", "1"]);
    }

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
            "HELVETICA-MEDIUM",
            "ACADEMICO",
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
    fn italic_names() {
        for s in [
            "TimesNewRomanPS-ItalicMT",
            "RNFXSD+NimbusRomNo9L-ReguItal",
            "Helvetica-Oblique",
            "NimbusRomNo9L-Regu-Slant_167",
            "ABCDEF+CMTI10",
            "SFTI1095",
            "ARIAL,ITALIC",
            "italic",
            "Arial,italic",
            "lato-italic",
        ] {
            assert!(is_italic_name(s), "{s}");
        }
        for s in [
            "Digital-7",
            "DIGITAL",
            "ITALIC+CMR10",
            "TrajanCapitals",
            "CMR10",
            "",
            "\u{e9}Helvetica",
        ] {
            assert!(!is_italic_name(s), "{s}");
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
