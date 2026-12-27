//! Running headers, footers and page numbers of untagged pages. Tagged files mark theirs as
//! artifacts.

use std::collections::{HashMap, HashSet};

use crate::draft::{Draft, Item, Kind, body};
use crate::headings::is_large;
use crate::text::is_page_number;

/// How much of the page height, at the top and at the bottom, can hold them.
const BAND: f64 = 0.1;
/// Text repeats when it is on this many pages, and on half of them.
const MIN_PAGES: usize = 3;
/// How far apart the pages with a header are, when left and right pages have their own.
const NEXT_PAGE: usize = 2;

/// Whether it is at the top, and its text with every number replaced: `Page 3` and `Page 12`
/// are the same.
type Key = (bool, String);

/// Takes them out of the drafts, returning the text taken from each page.
pub(crate) fn remove(drafts: &mut [Draft]) -> Vec<Vec<String>> {
    let body = body(drafts);
    let untagged = drafts.iter().filter(|d| !d.tagged);
    let mut pages: HashMap<Key, usize> = HashMap::new();
    for d in untagged.clone() {
        let keys: HashSet<Key> = d
            .items
            .iter()
            .filter_map(|i| candidate(i, d.height))
            .collect();
        for key in keys {
            *pages.entry(key).or_default() += 1;
        }
    }
    // Rounded down, so that left and right headers both repeat on an odd number of pages.
    let least = MIN_PAGES.max(untagged.count() / 2);
    let mut removed = Vec::with_capacity(drafts.len());
    for d in &mut *drafts {
        let mut taken = Vec::new();
        if !d.tagged {
            let height = d.height;
            d.items.retain_mut(|i| {
                let key = candidate(i, height);
                let Kind::Text { text, size, .. } = &mut i.kind else {
                    return true;
                };
                let keep = key.is_none_or(|k| {
                    pages.get(&k).is_none_or(|n| *n < least)
                        && (is_large(*size, body) || !is_page_number(text))
                });
                if !keep {
                    taken.push(std::mem::take(text));
                }
                keep
            });
        }
        removed.push(taken);
    }
    clear_headers(drafts, body);
    removed
}

/// Takes bold headers that are on too few pages to be removed, as those of an annex, for plain
/// text: they are no headings.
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
    let Some(top) = edge(item, height).filter(|_| !is_large(*size, body)) else {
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

fn candidate(item: &Item, height: f64) -> Option<Key> {
    let Kind::Text { text, .. } = &item.kind else {
        return None;
    };
    Some((edge(item, height)?, without_numbers(text)))
}

/// Whether the item is at the top of the page; `None` when it is not at the bottom either.
fn edge(item: &Item, height: f64) -> Option<bool> {
    let b = item.bbox?;
    let top = b.y1 <= BAND * height;
    (top || b.y0 >= (1. - BAND) * height).then_some(top)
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
