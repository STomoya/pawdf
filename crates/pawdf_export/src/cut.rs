//! Paragraphs cut by a page break.

use pawdf_layout::Line;
use pawdf_reader::PageContent;

use crate::draft::{Draft, Item, Kind, Sizes, main_size};
use crate::headings::Headings;
use crate::text::{SOFT_HYPHEN, is_page_number, join_lines, joins_cjk};
use crate::tree::Node;
use crate::wrap;

/// How far a paragraph's size is from the text's at most, in half points.
const SAME_SIZE: u32 = 1;

/// What tells whether a paragraph goes on over a page break.
pub(crate) struct Ends {
    /// Of most of its characters, in half points; 0 for turned text.
    size: u32,
    /// The width of its first word.
    word: Option<f64>,
    /// How wide a word its last line had room for.
    room: Option<f64>,
    /// Whether its last word is broken at a soft hyphen, which its text no longer shows.
    soft: bool,
}

impl Ends {
    /// Of the paragraph from line `first` to line `last` of the page's `lines`.
    pub(crate) fn new(
        lines: &[&Line],
        first: usize,
        last: usize,
        size: u32,
        content: &PageContent,
    ) -> Option<Self> {
        let end = lines.get(last)?;
        Some(Ends {
            size,
            word: wrap::word(lines.get(first)?, content),
            room: wrap::room(end, wrap::around(lines, last + 1)),
            soft: end.text.trim_end().ends_with(SOFT_HYPHEN),
        })
    }
}

/// For each page, the first half of the paragraph it starts with, as it goes before the page's
/// text; empty when the page starts with anything else.
pub(crate) fn first_halves(drafts: &[Draft], headings: &Headings) -> Vec<String> {
    let mut sizes = Sizes::new();
    for item in drafts.iter().flat_map(|d| &d.items) {
        if let (Some(text), Some(ends)) = (paragraph(item, headings), &item.ends) {
            *sizes.entry(ends.size).or_default() += text.chars().count();
        }
    }
    sizes.remove(&0);
    let body = main_size(&sizes);
    let pairs = drafts.windows(2);
    let halves = pairs.map(|p| match p {
        [before, page] => first_half(before, page, headings, body).unwrap_or_default(),
        _ => String::new(),
    });
    let halves = std::iter::once(String::new()).chain(halves);
    halves.take(drafts.len()).collect()
}

fn first_half(before: &Draft, page: &Draft, headings: &Headings, body: u32) -> Option<String> {
    let in_body = |ends: &&Ends| ends.size > 0 && ends.size.abs_diff(body) <= SAME_SIZE;
    let second = page.items.first()?;
    let text = paragraph(second, headings).filter(|t| !is_page_number(t))?;
    let word = second.ends.as_ref().filter(in_body)?.word?;
    for item in before.items.iter().rev() {
        if let Kind::Node(Node::Table(_) | Node::Image { .. }) = item.kind {
            continue;
        }
        let half = paragraph(item, headings)?;
        let ends = item.ends.as_ref()?;
        // Footnotes and captions.
        if !in_body(&ends) {
            continue;
        }
        if is_ended(half) || !goes_on(half, text) || ends.room.is_none_or(|room| word <= room) {
            return None;
        }
        let soft = if ends.soft { "\u{ad}" } else { "" };
        let whole = join_lines([format!("{half}{soft}").as_str(), text]);
        return whole.strip_suffix(text).map(str::to_owned);
    }
    None
}

fn paragraph<'a>(item: &'a Item, headings: &Headings) -> Option<&'a str> {
    match &item.kind {
        Kind::Node(Node::Paragraph { text }) => Some(text),
        Kind::Text { text, .. } if headings.level(&item.kind).is_none() => Some(text),
        _ => None,
    }
}

/// Whether the text ends as a sentence or before a list, also with closing marks or the number of a
/// note after that.
fn is_ended(text: &str) -> bool {
    let closing = |c: char| {
        c.is_numeric()
            || matches!(
                c,
                ')' | ']' | '"' | '\'' | '”' | '’' | '»' | '」' | '』' | '）' | '*'
            )
    };
    let text = text.trim_end_matches(closing);
    text.ends_with([
        '.', '!', '?', ':', ';', '…', '。', '．', '｡', '！', '？', '：', '；',
    ])
}

/// Whether `text` starts in the middle of a sentence.
fn goes_on(half: &str, text: &str) -> bool {
    let (Some(last), Some(first)) = (half.chars().next_back(), text.chars().next()) else {
        return false;
    };
    // `２．` starts an item.
    first.is_lowercase() || !first.is_numeric() && joins_cjk(last, first)
}
