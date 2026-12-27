//! A page between analysis and output: text whose role still depends on the whole document,
//! among nodes that are already final.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use pawdf_layout::Layout;
use pawdf_layout::pdfminer::{self, Params};
use pawdf_reader::{Diagnostic, Glyph, Matrix, Page, PageContent, Rect};

use crate::Error;
use crate::text::join_lines;
use crate::tree::{Node, PageExport};

/// A block with more lines than this is never a heading.
const HEADING_LINES: usize = 3;
/// How much larger than the body text a heading is.
const HEADING_SCALE: f64 = 1.2;
/// Fewer letters and digits than this are a drop cap or a stray symbol, not a heading.
const HEADING_CHARS: usize = 2;

/// An image with fewer samples than this on a side is decoration.
const IMAGE_SAMPLES: u32 = 16;
/// An image covering less of the page than this is decoration.
const IMAGE_AREA: f64 = 0.01;

/// Characters shown at each font size, in half points.
pub(crate) type Sizes = BTreeMap<u32, usize>;

pub(crate) struct Draft {
    pub items: Vec<Item>,
    /// Height of the displayed page.
    pub height: f64,
    pub tagged: bool,
    /// Of an untagged page; empty for a tagged one, whose headings are marked.
    pub sizes: Sizes,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) struct Item {
    /// In display space.
    pub bbox: Option<Rect>,
    pub kind: Kind,
}

pub(crate) enum Kind {
    Text {
        text: String,
        lines: usize,
        /// Its smallest glyph's, in half points.
        size: u32,
    },
    Node(Node),
}

pub(crate) fn height(page: &Page) -> f64 {
    page.display_matrix().transform_rect(page.crop_box()).y1
}

/// The font size as displayed, in half points; `None` for whitespace and degenerate glyphs. The
/// text rendering matrix includes the font size (§9.4.4).
fn size(g: &Glyph) -> Option<u32> {
    let size = (g.matrix.c.hypot(g.matrix.d) * 2.).round();
    (size.is_finite() && size > 0. && !g.text.trim().is_empty()).then_some(size as u32)
}

pub(crate) fn sizes(content: &PageContent) -> Sizes {
    let mut out = Sizes::new();
    for g in content.glyphs.iter().filter(|g| !g.hidden) {
        if let Some(s) = size(g) {
            *out.entry(s).or_default() += g.text.chars().count();
        }
    }
    out
}

/// Gives each span with `/ActualText` that text (§14.9.4). Its first visible glyph takes all of
/// it, so that layout still groups the span where it is drawn.
pub(crate) fn apply_actual_text(content: &mut PageContent) {
    for m in &content.marked_contents {
        if let Some(text) = &m.actual_text {
            replace_text(&mut content.glyphs, m.glyphs.clone(), text);
        }
    }
}

/// Gives the first visible glyph `at` these indices all of `text`, and the others none.
pub(crate) fn replace_text(glyphs: &mut [Glyph], at: impl IntoIterator<Item = usize>, text: &str) {
    let mut text = Some(text);
    for i in at {
        if let Some(g) = glyphs.get_mut(i).filter(|g| !g.hidden) {
            g.text = text.take().unwrap_or_default().to_owned();
        }
    }
}

pub(crate) fn finite(r: &Rect) -> bool {
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite())
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    Rect {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

/// Union of the glyphs' boxes in display space.
pub(crate) fn glyphs_box(
    content: &PageContent,
    display: &Matrix,
    glyphs: impl IntoIterator<Item = usize>,
) -> Option<Rect> {
    glyphs
        .into_iter()
        .filter_map(|g| content.glyphs.get(g))
        .map(|g| display.transform_rect(g.bbox))
        .filter(finite)
        .reduce(union)
}

/// Adds the diagnostics not yet there: each layout pass over a page reports the same glyphs.
pub(crate) fn add_diagnostics(to: &mut Vec<Diagnostic>, from: Vec<Diagnostic>) {
    for d in from {
        if !to.contains(&d) {
            to.push(d);
        }
    }
}

/// The page's visible text, one item per layout block, in reading order.
pub(crate) fn text_items(
    content: &PageContent,
    page: &Page,
    params: &Params,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Item>, Error> {
    let Layout {
        blocks,
        diagnostics: found,
    } = pdfminer::analyze(content, page.media_box(), page.rotate(), params)?;
    add_diagnostics(diagnostics, found);
    let display = page.display_matrix();
    let items = blocks.iter().filter_map(|b| {
        let text = join_lines(b.lines.iter().map(|l| l.text.as_str()));
        if text.is_empty() {
            return None;
        }
        let glyphs = || b.lines.iter().flat_map(|l| l.glyphs.iter().copied());
        Some(Item {
            bbox: glyphs_box(content, &display, glyphs()),
            kind: Kind::Text {
                text,
                lines: b.lines.len(),
                size: glyphs()
                    .filter_map(|g| size(content.glyphs.get(g)?))
                    .min()
                    .unwrap_or(0),
            },
        })
    });
    Ok(items.collect())
}

/// A cell's text on one line.
pub(crate) fn cell_text(layout: &Layout) -> String {
    let lines = layout.blocks.iter().flat_map(|b| &b.lines);
    join_lines(lines.map(|l| l.text.as_str()))
}

fn area(r: &Rect) -> f64 {
    (r.x1 - r.x0) * (r.y1 - r.y0)
}

/// The part of a user-space box inside the clip and the page, in display space.
pub(crate) fn visible(bbox: Rect, clip: Option<Rect>, page: &Page) -> Option<Rect> {
    let mut shown = bbox;
    for by in clip.into_iter().chain([page.crop_box()]) {
        let meet = shown.x0 <= by.x1 && by.x0 <= shown.x1 && shown.y0 <= by.y1 && by.y0 <= shown.y1;
        if !meet {
            return None;
        }
        shown = shown.intersect(&by);
    }
    Some(page.display_matrix().transform_rect(shown)).filter(finite)
}

/// The visible part of image `i` in display space; `None` when nothing of it shows.
pub(crate) fn image_box(content: &PageContent, i: usize, page: &Page) -> Option<Rect> {
    let image = content.images.get(i).filter(|i| !i.hidden)?;
    visible(image.bbox, image.clip, page).filter(|b| area(b) > 0.)
}

/// The images not `taken` by a tagged figure, without decoration.
pub(crate) fn loose_images(content: &PageContent, page: &Page, taken: &[bool]) -> Vec<Item> {
    let least = IMAGE_AREA * area(&page.crop_box());
    let images = content.images.iter().enumerate();
    images
        .filter(|(i, _)| !taken.get(*i).is_some_and(|t| *t))
        .filter(|(_, m)| m.width.min(m.height) >= IMAGE_SAMPLES)
        .filter_map(|(i, _)| {
            let bbox = image_box(content, i, page).filter(|b| area(b) >= least)?;
            Some(Item {
                bbox: Some(bbox),
                kind: Kind::Node(Node::Image {
                    index: Some(i),
                    bbox,
                    alt: None,
                }),
            })
        })
        .collect()
}

/// Puts each new item where a reader of its column would meet it.
pub(crate) fn insert(items: &mut Vec<Item>, new: Vec<Item>) {
    let mut boxes: Vec<_> = items.iter().map(|i| i.bbox).collect();
    for item in new {
        let at = item.bbox.map_or(items.len(), |b| position(&boxes, &b));
        boxes.insert(at, item.bbox);
        items.insert(at, item);
    }
}

/// Where `item` goes among boxes in reading order: next to the vertically nearest one that
/// shares its column.
fn position(boxes: &[Option<Rect>], item: &Rect) -> usize {
    let middle = |r: &Rect| (r.y0 + r.y1) / 2.;
    let after = |b: &Rect| middle(b) <= middle(item);
    let gap = |b: &Rect| (item.y0 - b.y1).max(b.y0 - item.y1).max(0.);
    let boxes = || {
        boxes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| Some((i, b.as_ref()?)))
    };
    let nearest = boxes()
        .filter(|(_, b)| b.x0 < item.x1 && item.x0 < b.x1)
        .min_by(|(_, a), (_, b)| gap(a).total_cmp(&gap(b)));
    match nearest {
        Some((i, b)) => i + usize::from(after(b)),
        None => boxes()
            .filter(|(_, b)| after(b))
            .last()
            .map_or(0, |(i, _)| i + 1),
    }
}

/// Which text is a heading, from the sizes used across a set of pages.
pub(crate) struct Headings {
    /// The size of most characters.
    body: u32,
    /// The sizes of headings, largest first.
    ranks: Vec<u32>,
}

impl Headings {
    pub(crate) fn new(drafts: &[Draft]) -> Self {
        let mut sizes = Sizes::new();
        for (s, n) in drafts.iter().flat_map(|d| &d.sizes) {
            *sizes.entry(*s).or_default() += n;
        }
        let most = sizes.iter().max_by_key(|(s, n)| (**n, Reverse(**s)));
        let body = most.map_or(0, |(s, _)| *s);
        let items = drafts.iter().flat_map(|d| &d.items);
        let found: BTreeSet<u32> = items.filter_map(|i| heading(&i.kind, body)).collect();
        Headings {
            body,
            ranks: found.into_iter().rev().collect(),
        }
    }

    fn level(&self, kind: &Kind) -> Option<u8> {
        let size = heading(kind, self.body)?;
        let rank = self.ranks.iter().take(5).position(|r| *r == size);
        Some(rank.unwrap_or(5) as u8 + 1)
    }
}

/// The size of text that is a heading over `body` text.
fn heading(kind: &Kind, body: u32) -> Option<u32> {
    let Kind::Text { text, lines, size } = kind else {
        return None;
    };
    let chars = text.chars().filter(|c| c.is_alphanumeric());
    (*lines <= HEADING_LINES
        && f64::from(*size) >= HEADING_SCALE * f64::from(body)
        && chars.take(HEADING_CHARS).count() == HEADING_CHARS)
        .then_some(*size)
}

impl Draft {
    pub(crate) fn finish(self, headings: &Headings) -> PageExport {
        let nodes = self.items.into_iter().map(|i| {
            let level = headings.level(&i.kind);
            match (i.kind, level) {
                (Kind::Node(n), _) => n,
                (Kind::Text { text, .. }, Some(level)) => Node::Heading { level, text },
                (Kind::Text { text, .. }, None) => Node::Paragraph { text },
            }
        });
        PageExport {
            nodes: nodes.collect(),
            removed: Vec::new(),
            diagnostics: self.diagnostics,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    #[test]
    fn items_are_placed_by_their_column() {
        let page = [
            rect(50., 50., 550., 80.),
            rect(50., 120., 290., 300.),
            rect(50., 320., 290., 400.),
            rect(310., 250., 550., 300.),
            rect(310., 320., 550., 400.),
            rect(50., 750., 550., 760.),
        ]
        .map(Some);
        for (item, want) in [
            (rect(310., 120., 550., 240.), 3),
            (rect(50., 410., 290., 600.), 3),
            (rect(560., 330., 590., 340.), 4),
            (rect(50., 0., 550., 40.), 0),
        ] {
            assert_eq!(position(&page, &item), want, "{item:?}");
        }
        assert_eq!(position(&[], &page[0].unwrap()), 0);
        assert_eq!(position(&[None, None], &page[0].unwrap()), 0);
    }
}
