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
    for mut block in blocks {
        let around = around(&lines, start);
        start += block.len();
        let before = out.last().map_or(&[][..], Vec::as_slice);
        let alone: Vec<_> = block.iter().map(|l| (l.style, l.bold)).collect();
        let mut joins = false;
        if let (Some(a), Some(b)) = (before.last(), block.first_mut())
            && goes_on(a.line, b.line, around, content)
        {
            a.lead(b);
            joins = a.continues(b, numbered);
        }
        SetLine::lead_all(&mut block);
        joins = joins && one_heading(before, &block);
        // A title that has no room for the block does not go on in it.
        if !joins && before.last().is_some_and(|a| a.bold) {
            for (l, set) in block.iter_mut().zip(alone) {
                (l.style, l.bold) = set;
            }
            SetLine::lead_all(&mut block);
        }
        match out.last_mut() {
            Some(before) if joins => before.extend(block),
            _ => out.push(block),
        }
    }
    out
}

/// The lines near the end of line `end - 1`.
pub(crate) fn around<'a, 'b>(lines: &'b [&'a Line], end: usize) -> &'b [&'a Line] {
    let from = end.saturating_sub(COLUMN_LINES + 1);
    let to = lines.len().min(end + COLUMN_LINES);
    lines.get(from..to).unwrap_or_default()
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

/// Whether `a` was wrapped and goes on in `b`: the first word of `b` would not have fitted in the
/// column.
fn goes_on(a: &Line, b: &Line, around: &[&Line], content: &PageContent) -> bool {
    let h = height(a);
    let gap = a.bbox.y0 - b.bbox.y1;
    let near = in_column(a, b)
        && (-0.5 * h..=LINE_GAP * h).contains(&gap)
        // `2016.` ends a reference.
        && (b.text.trim_end().ends_with('.') || !is_page_number(&b.text));
    near && word(b, content)
        .zip(room(a, around))
        .is_some_and(|(word, room)| word > room)
}

fn height(line: &Line) -> f64 {
    line.bbox.y1 - line.bbox.y0
}

/// Whether `other` is a line of the text that `line` is in, by its height and place.
fn in_column(line: &Line, other: &Line) -> bool {
    other.orientation == Orientation::Horizontal
        && (height(other) - height(line)).abs() <= SAME_HEIGHT * height(line)
        && other.bbox.x0 < line.bbox.x1
        && line.bbox.x0 < other.bbox.x1
}

/// How wide a word the line had room for in its column, below 0 for none; `None` when it is not
/// of a text.
pub(crate) fn room(line: &Line, around: &[&Line]) -> Option<f64> {
    if line.orientation != Orientation::Horizontal || !line.is_wide() || has_leader(&line.text) {
        return None;
    }
    let ends = around.iter().filter(|l| in_column(line, l));
    let edge = ends.map(|l| l.bbox.x1).fold(line.bbox.x1, f64::max);
    Some(edge - line.bbox.x1 - SPACE * height(line))
}

/// The width of the line's first word.
pub(crate) fn word(line: &Line, content: &PageContent) -> Option<f64> {
    let glyphs = line.words.iter().take(1).flat_map(|w| &w.glyphs);
    let glyphs = glyphs.filter_map(|g| content.glyphs.get(*g));
    first_word(glyphs.map(|g| (g.text.as_str(), g.advance)))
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
