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
    for d in drafts {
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
    removed
}

fn candidate(item: &Item, height: f64) -> Option<Key> {
    let (Kind::Text { text, .. }, Some(b)) = (&item.kind, item.bbox) else {
        return None;
    };
    let top = b.y1 <= BAND * height;
    (top || b.y0 >= (1. - BAND) * height).then(|| (top, without_numbers(text)))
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
