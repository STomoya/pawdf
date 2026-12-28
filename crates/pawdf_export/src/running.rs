//! Running headers, footers and page numbers of untagged pages. Tagged files mark theirs as
//! artifacts.

use std::collections::HashMap;

use crate::draft::{Draft, Item, Kind, body};
use crate::headings::is_large;
use crate::text::is_page_number;

/// How much of the page height, at the top and at the bottom, can hold those that repeat.
const PLACE_BAND: f64 = 0.15;
/// How far apart two lines at the same place are, as a share of the page height: less than a line.
const PLACE: f64 = 0.01;
/// How much of it can hold page numbers that do not repeat, and bold headers. Numbers further in
/// can be of a table.
const BAND: f64 = 0.1;
/// Lines repeat at a place on this many pages, and on half of them.
const MIN_PAGES: usize = 3;
/// How far apart pages with the same line are, when left and right pages have their own.
const NEXT_PAGE: usize = 2;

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
                let Kind::Text { text, size, .. } = &mut i.kind else {
                    return true;
                };
                // Large text is usually a title, which slides can repeat.
                let keep = is_large(*size, body) || !(repeats || at_edge && is_page_number(text));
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
            if repeats && let Kind::Text { bold, .. } = &mut i.kind {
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
        size,
        bold: true,
        ..
    } = &item.kind
    else {
        return Vec::new();
    };
    let Some(top) = edge(item, height, BAND).filter(|_| !is_large(*size, body)) else {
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

/// For every item of the untagged pages, whether it is where lines repeat from page to page. The
/// lines there can differ, as headers that name the section do.
fn repeated(drafts: &[Draft]) -> Vec<bool> {
    let untagged = drafts.iter().filter(|d| !d.tagged).enumerate();
    // Rounded down, so that left and right headers both repeat on an odd number of pages.
    let least = MIN_PAGES.max(untagged.clone().count() / 2);
    let mut lines = Vec::new();
    let mut found: HashMap<String, HashMap<usize, Vec<f64>>> = HashMap::new();
    for (page, d) in untagged {
        for i in &d.items {
            let line = line(i, d.height);
            if let Some((text, y)) = &line {
                let pages = found.entry(text.clone()).or_default();
                pages.entry(page).or_default().push(*y);
            }
            lines.push((page, line));
        }
    }
    for ys in found.values_mut().flat_map(HashMap::values_mut) {
        ys.sort_by(f64::total_cmp);
    }
    let mut places: Vec<(f64, usize, usize)> = Vec::new();
    for (i, (page, line)) in lines.iter().enumerate() {
        if let Some((text, y)) = line
            && let Some(pages) = found.get(text)
            && is_near(pages, *page, *y)
        {
            places.push((*y, *page, i));
        }
    }
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![false; lines.len()];
    let (mut start, mut end) = (0, 0);
    let mut pages: HashMap<usize, usize> = HashMap::new();
    for (y, _, i) in &places {
        while let Some((_, page, _)) = places.get(end).filter(|l| l.0 <= y + PLACE) {
            *pages.entry(*page).or_default() += 1;
            end += 1;
        }
        while let Some((_, page, _)) = places.get(start).filter(|l| l.0 < y - PLACE) {
            if let Some(n) = pages.get_mut(page) {
                *n -= 1;
                if *n == 0 {
                    pages.remove(page);
                }
            }
            start += 1;
        }
        out[*i] = pages.len() >= least;
    }
    out
}

/// Whether a text, found at these sorted heights of these pages, is at height `y` of a page near
/// this one.
fn is_near(found: &HashMap<usize, Vec<f64>>, page: usize, y: f64) -> bool {
    (page.saturating_sub(NEXT_PAGE)..=page + NEXT_PAGE)
        .filter(|other| *other != page)
        .filter_map(|other| found.get(&other))
        .any(|ys| {
            let first = ys.partition_point(|other| *other < y - PLACE);
            ys.get(first).is_some_and(|other| *other <= y + PLACE)
        })
}

/// A text at the top or bottom of the page with every number replaced, so that `Page 3` and
/// `Page 12` are the same, and where it ends as a share of the page height.
fn line(item: &Item, height: f64) -> Option<(String, f64)> {
    let Kind::Text { text, .. } = &item.kind else {
        return None;
    };
    edge(item, height, PLACE_BAND)?;
    Some((without_numbers(text), item.bbox?.y1 / height))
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

#[cfg(test)]
mod tests {
    use super::*;
    use pawdf_reader::Rect;

    #[test]
    fn page_without_a_height_has_no_edge() {
        let item = Item {
            bbox: Some(Rect {
                x0: 0.,
                y0: -10.,
                x1: 50.,
                y1: 0.,
            }),
            kind: Kind::Node(crate::Node::Paragraph {
                text: String::new(),
            }),
        };
        assert_eq!(edge(&item, 0., BAND), None);
    }
}
