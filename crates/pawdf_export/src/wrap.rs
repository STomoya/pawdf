//! Lines of one text that layout analysis put in different blocks: it goes by spacing and
//! alignment, which wide line spacing and indents defeat.

use pawdf_layout::{Line, Orientation};
use pawdf_reader::PageContent;

use crate::headings::{HEADING_LINES, SetLine, Style, has_leader};
use crate::text::{is_cjk, is_page_number};

/// The largest gap between lines of one text, in line heights: no blank line fits.
const LINE_GAP: f64 = 1.;
/// How much the heights of such lines differ at most.
const SAME_HEIGHT: f64 = 0.15;
/// A line narrower than this many line heights is a table's cell or a chart's label.
const MIN_WIDTH: f64 = 10.;
/// The width of a space, in line heights.
const SPACE: f64 = 0.2;
/// How many lines before and after one are looked at for the edge of its column.
const COLUMN_LINES: usize = 64;

/// Appends each block to the one before it in reading order when its text goes on there.
pub(crate) fn join<'a>(
    blocks: Vec<Vec<SetLine<'a>>>,
    content: &PageContent,
    numbered: bool,
) -> Vec<Vec<SetLine<'a>>> {
    let lines: Vec<&Line> = blocks.iter().flatten().map(|l| l.line).collect();
    let mut out: Vec<Vec<SetLine>> = Vec::with_capacity(blocks.len());
    let mut start = 0_usize;
    for block in blocks {
        let from = start.saturating_sub(COLUMN_LINES + 1);
        let to = lines.len().min(start + COLUMN_LINES);
        let around = lines.get(from..to).unwrap_or_default();
        start += block.len();
        let last = out.last().and_then(|b| b.last());
        let joins = last.zip(block.first()).is_some_and(|(a, b)| {
            a.continues(b, numbered)
                && one_heading(out.last().map_or(&[], Vec::as_slice), &block)
                && goes_on(a.line, b.line, around, content)
        });
        match out.last_mut() {
            Some(before) if joins => before.extend(block),
            _ => out.push(block),
        }
    }
    out
}

/// Whether the lines where two blocks meet make one heading together, or are none.
fn one_heading(before: &[SetLine], after: &[SetLine]) -> bool {
    let (Some(a), Some(b)) = (before.last(), after.first()) else {
        return false;
    };
    if a.style == Style::Plain {
        // The number of a heading that is beside it, in a block of its own.
        return !(b.bold && b.is_number());
    }
    let alike = |l: &&SetLine| l.style == a.style;
    let lines =
        before.iter().rev().take_while(alike).count() + after.iter().take_while(alike).count();
    a.style == b.style && !b.is_number() && lines <= HEADING_LINES
}

/// Whether the line is of a text, not a cell or a label.
pub(crate) fn is_wide(line: &Line) -> bool {
    let b = line.bbox;
    b.x1 - b.x0 >= MIN_WIDTH * (b.y1 - b.y0)
}

/// Whether `a` was wrapped and goes on in `b`: the first word of `b` would not have fitted in the
/// column.
fn goes_on(a: &Line, b: &Line, around: &[&Line], content: &PageContent) -> bool {
    let height = |l: &Line| l.bbox.y1 - l.bbox.y0;
    let h = height(a);
    let beside = |l: &Line| {
        l.orientation == Orientation::Horizontal
            && (height(l) - h).abs() <= SAME_HEIGHT * h
            && l.bbox.x0 < a.bbox.x1
            && a.bbox.x0 < l.bbox.x1
    };
    let gap = a.bbox.y0 - b.bbox.y1;
    let near = a.orientation == Orientation::Horizontal
        && beside(b)
        && (-0.5 * h..=LINE_GAP * h).contains(&gap)
        && is_wide(a)
        && !has_leader(&a.text)
        // `2016.` ends a reference.
        && (b.text.trim_end().ends_with('.') || !is_page_number(&b.text));
    if !near {
        return false;
    }
    let word = b.words.iter().take(1).flat_map(|w| &w.glyphs);
    let word = word.filter_map(|g| content.glyphs.get(*g));
    let Some(word) = first_word(word.map(|g| (g.text.as_str(), g.advance))) else {
        return false;
    };
    let end = a.bbox.x1 + SPACE * h + word;
    !around.iter().any(|l| beside(l) && l.bbox.x1 >= end)
}

/// The width of a word, given as its glyphs' texts and advances, up to where it could first be
/// broken. Chinese and Japanese can be broken at each character.
fn first_word<'a>(glyphs: impl IntoIterator<Item = (&'a str, f64)>) -> Option<f64> {
    let mut width = 0.;
    for (text, advance) in glyphs {
        let cjk = text.starts_with(is_cjk);
        if cjk && width > 0. {
            break;
        }
        width += advance.abs();
        if cjk {
            break;
        }
    }
    (width.is_finite() && width > 0.).then_some(width)
}

#[cfg(test)]
mod tests {
    use super::first_word;

    #[test]
    fn first_words() {
        for (text, want) in [
            ("word", Some(4.)),
            ("HTTPレスポンス", Some(4.)),
            ("これは", Some(1.)),
            ("", None),
        ] {
            let glyphs: Vec<String> = text.chars().map(String::from).collect();
            let glyphs = glyphs.iter().map(|g| (g.as_str(), 1.));
            assert_eq!(first_word(glyphs), want, "{text}");
        }
        assert_eq!(first_word([("a", f64::NAN)]), None);
        assert_eq!(first_word([("a", 0.)]), None);
    }
}
