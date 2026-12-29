//! Running headers, footers and page numbers of untagged pages. Tagged files mark theirs as
//! artifacts.

use std::collections::HashMap;

use crate::draft::{Draft, Item, Kind, body};
use crate::headings::is_large;
use crate::text::is_page_number;

/// How much of the page height, at the top and at the bottom, can hold those that repeat.
const PLACE_BAND: f64 = 0.15;
/// How far apart two lines at the same place are, in points: less than a line.
const PLACE: f64 = 8.;
/// How much of it can hold page numbers that do not repeat, and bold headers. Numbers further in
/// can be of a table.
const BAND: f64 = 0.1;
/// Lines repeat at a place on this many pages, and on half of them.
const MIN_PAGES: usize = 3;
/// How far apart pages with the same line are, when left and right pages have their own.
const NEXT_PAGE: usize = 2;
/// More lines than this with one text at one place are of no header: they are not looked at.
const SAME_LINES: usize = 64;

/// Takes them out of the drafts, returning the text taken from each page.
pub(crate) fn remove(drafts: &mut [Draft]) -> Vec<Vec<String>> {
    let body = body(drafts);
    clear_headers(drafts, body);
    let mut repeated = repeated(drafts).into_iter();
    let mut removed = Vec::with_capacity(drafts.len());
    for d in &mut *drafts {
        let mut taken = Vec::new();
        if !d.tagged {
            let height = d.height;
            d.items.retain_mut(|i| {
                let repeats = repeated.next().unwrap_or_default();
                let at_edge = edge(i, height, BAND).is_some();
                let Kind::Text { text, main, .. } = &mut i.kind else {
                    return true;
                };
                // Large text is usually a title, which slides can repeat.
                let keep = is_large(*main, body) || !(repeats || at_edge && is_page_number(text));
                if !keep {
                    taken.push(std::mem::take(text));
                }
                keep
            });
        }
        removed.push(taken);
    }
    removed
}

/// Takes bold headers of nearby pages for plain text: those that are not removed, as they are on too
/// few pages or a little further in on one, are no headings.
fn clear_headers(drafts: &mut [Draft], body: u32) {
    let mut found: HashMap<Header, Vec<usize>> = HashMap::new();
    for (page, d) in drafts.iter().enumerate().filter(|(_, d)| !d.tagged) {
        for i in &d.items {
            for key in bold_header(i, page, d.height, body) {
                found.entry(key).or_default().push(page);
            }
        }
    }
    for pages in found.values_mut() {
        pages.dedup();
        let near = pages.chunk_by(|a, b| b - a <= NEXT_PAGE);
        *pages = near
            .filter(|p| p.len() >= MIN_PAGES)
            .flatten()
            .copied()
            .collect();
    }
    for (page, d) in drafts.iter_mut().enumerate() {
        let height = d.height;
        for i in &mut d.items {
            let repeats = bold_header(i, page, height, body).iter().any(|key| {
                let pages = found.get(key);
                pages.is_some_and(|pages| pages.binary_search(&page).is_ok())
            });
            if repeats
                && let Kind::Text {
                    size, main, bold, ..
                } = &mut i.kind
            {
                *size = *main;
                *bold = false;
            }
        }
    }
}

/// Whether a header is at the top, its text without the page number, and how far that number is
/// from the page's index: the same on every page, while a chapter's number is not.
type Header = (bool, String, Option<i64>);

/// The headers that a bold line of the body's size could be: with a page number before it, after
/// it, or without one.
fn bold_header(item: &Item, page: usize, height: f64, body: u32) -> Vec<Header> {
    let Kind::Text {
        text,
        main,
        bold: true,
        ..
    } = &item.kind
    else {
        return Vec::new();
    };
    let Some(top) = edge(item, height, BAND).filter(|_| !is_large(*main, body)) else {
        return Vec::new();
    };
    let offset = |number: &str| Some(i64::from(number.parse::<u32>().ok()?) - page as i64);
    let numbered = [
        text.split_once(char::is_whitespace),
        text.rsplit_once(char::is_whitespace).map(|(a, b)| (b, a)),
    ];
    let numbered = numbered.into_iter().flatten().filter_map(|(number, rest)| {
        let offset = offset(number)?;
        Some((top, rest.to_owned(), Some(offset)))
    });
    numbered.chain([(top, text.clone(), None)]).collect()
}

/// A text at the top or bottom of an untagged page.
struct Line {
    /// Of the document.
    index: usize,
    /// Among the untagged pages.
    page: usize,
    top: bool,
    /// Where it ends, in points from the top or bottom edge, whichever is near: pages can differ in
    /// height.
    y: f64,
    /// With every number replaced, so that `Page 3` and `Page 12` are the same.
    text: String,
    numbers: Vec<String>,
}

/// For every item of the untagged pages, whether it is where lines repeat from page to page. The
/// lines there can differ, as headers that name the section do.
fn repeated(drafts: &[Draft]) -> Vec<bool> {
    let untagged = drafts.iter().enumerate().filter(|(_, d)| !d.tagged);
    // Rounded down, so that left and right headers both repeat on an odd number of pages.
    let least = MIN_PAGES.max(untagged.clone().count() / 2);
    let mut lines = Vec::new();
    for (page, (index, d)) in untagged.enumerate() {
        lines.extend(d.items.iter().map(|i| line(i, d.height, index, page)));
    }
    let mut found: HashMap<(bool, &str), HashMap<usize, Vec<&Line>>> = HashMap::new();
    for l in lines.iter().flatten() {
        let pages = found.entry((l.top, &l.text)).or_default();
        pages.entry(l.page).or_default().push(l);
    }
    for same in found.values_mut().flat_map(HashMap::values_mut) {
        same.sort_by(|a, b| a.y.total_cmp(&b.y));
    }
    let mut out = vec![false; lines.len()];
    for top in [true, false] {
        let mut places: Vec<(&Line, usize)> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            if let Some(l) = l.as_ref().filter(|l| l.top == top)
                && let Some(pages) = found.get(&(top, l.text.as_str()))
                && is_near(pages, l)
            {
                places.push((l, i));
            }
        }
        places.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        let (mut start, mut end) = (0, 0);
        let mut pages: HashMap<usize, usize> = HashMap::new();
        for (l, i) in &places {
            while let Some((other, _)) = places.get(end).filter(|o| o.0.y <= l.y + PLACE) {
                *pages.entry(other.page).or_default() += 1;
                end += 1;
            }
            while let Some((other, _)) = places.get(start).filter(|o| o.0.y < l.y - PLACE) {
                if let Some(n) = pages.get_mut(&other.page) {
                    *n -= 1;
                    if *n == 0 {
                        pages.remove(&other.page);
                    }
                }
                start += 1;
            }
            out[*i] = pages.len() >= least;
        }
    }
    out
}

/// Whether a page near this one has the line at the same place. `found` has the lines of each page
/// with its text, sorted by height.
fn is_near(found: &HashMap<usize, Vec<&Line>>, line: &Line) -> bool {
    (line.page.saturating_sub(NEXT_PAGE)..=line.page + NEXT_PAGE)
        .filter(|page| *page != line.page)
        .filter_map(|page| found.get(&page))
        .any(|same| {
            let first = same.partition_point(|l| l.y < line.y - PLACE);
            let here = same.iter().skip(first).take(SAME_LINES);
            here.take_while(|l| l.y <= line.y + PLACE)
                .any(|l| have_same_numbers(l, line))
        })
}

/// Whether each number is the same in both, or counts with the pages: those of a table or an
/// invoice are its content.
fn have_same_numbers(a: &Line, b: &Line) -> bool {
    let counts = |x: &str, y: &str| {
        let (Ok(x), Ok(y)) = (x.parse::<i64>(), y.parse::<i64>()) else {
            return false;
        };
        y - x == b.index as i64 - a.index as i64
    };
    a.numbers.len() == b.numbers.len()
        && a.numbers
            .iter()
            .zip(&b.numbers)
            .all(|(x, y)| x == y || counts(x, y))
}

fn line(item: &Item, height: f64, index: usize, page: usize) -> Option<Line> {
    let Kind::Text { text, .. } = &item.kind else {
        return None;
    };
    let top = edge(item, height, PLACE_BAND)?;
    let y = item.bbox?.y1;
    Some(Line {
        index,
        page,
        top,
        y: if top { y } else { height - y },
        text: without_numbers(text),
        numbers: numbers(text),
    })
}

/// Whether the item is in this share of the page at its top; `None` when it is not at the bottom
/// either.
fn edge(item: &Item, height: f64, band: f64) -> Option<bool> {
    let b = item.bbox.filter(|_| height > 0.)?;
    let top = b.y1 <= band * height;
    (top || b.y0 >= (1. - band) * height).then_some(top)
}

fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c.is_numeric() {
            false => out.push(c),
            true if !out.ends_with('#') => out.push('#'),
            true => {}
        }
    }
    out
}

/// The numbers of a text, with full-width digits as ASCII.
fn numbers(text: &str) -> Vec<String> {
    let ascii = |c: char| match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        _ => c,
    };
    text.split(|c: char| !c.is_numeric())
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().map(ascii).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pawdf_reader::Rect;

    #[test]
    fn numbers_of_a_text() {
        assert_eq!(numbers("§7.12, page 003"), ["7", "12", "003"]);
        assert_eq!(numbers("第１２頁"), ["12"]);
        assert_eq!(numbers("no. #"), [""; 0]);
    }

    #[test]
    fn page_without_a_height_has_no_edge() {
        let item = Item {
            bbox: Some(Rect {
                x0: 0.,
                y0: -10.,
                x1: 50.,
                y1: 0.,
            }),
            ends: None,
            kind: Kind::Node(crate::Node::Paragraph {
                text: String::new(),
            }),
        };
        assert_eq!(edge(&item, 0., BAND), None);
    }
}
