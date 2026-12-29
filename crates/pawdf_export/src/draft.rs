//! A page between analysis and output: text whose role still depends on the whole document,
//! among nodes that are already final.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use pawdf_layout::pdfminer::{self, Params};
use pawdf_layout::{Block, Layout, Line, Orientation};
use pawdf_reader::{Diagnostic, Glyph, Matrix, Page, PageContent, Rect, Rotation};

use crate::Error;
use crate::cut::Ends;
use crate::headings::{self, Headings, SetLine, Style};
use crate::text::join_lines;
use crate::tree::{Node, PageExport};
use crate::wrap;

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
    /// Those of them in wide lines.
    pub wide: Sizes,
    /// How many characters of `sizes` are bold.
    pub bold: usize,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) struct Item {
    /// In display space.
    pub bbox: Option<Rect>,
    pub kind: Kind,
    /// Of a paragraph.
    pub ends: Option<Ends>,
}

pub(crate) enum Kind {
    Text {
        text: String,
        lines: usize,
        /// Its [`title_size`], in half points.
        size: u32,
        /// That of most of its characters.
        main: u32,
        bold: bool,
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
    count_sizes(content.glyphs.iter().filter(|g| !g.hidden))
}

pub(crate) fn count_sizes<'a>(glyphs: impl IntoIterator<Item = &'a Glyph>) -> Sizes {
    let mut out = Sizes::new();
    for g in glyphs {
        if let Some(s) = size(g) {
            *out.entry(s).or_default() += g.text.chars().count();
        }
    }
    out
}

fn add(to: &mut Sizes, sizes: &Sizes) {
    for (s, n) in sizes {
        *to.entry(*s).or_default() += n;
    }
}

/// The size of most characters, the smaller one of equals; 0 without any.
pub(crate) fn main_size(sizes: &Sizes) -> u32 {
    let most = sizes.iter().max_by_key(|(s, n)| (**n, Reverse(**s)));
    most.map_or(0, |(s, _)| *s)
}

/// The size of a title set in these glyphs: its first letter's or most characters', the larger one.
/// Note marks, small capitals and code words are smaller than the title they are in.
fn title_size<'a>(glyphs: impl Iterator<Item = &'a Glyph> + Clone, text: &str) -> u32 {
    let most = main_size(&count_sizes(glyphs.clone()));
    let mut letters = glyphs.flat_map(|g| {
        let letters = g.text.chars().filter(|c| c.is_alphabetic());
        letters.filter_map(|_| size(g))
    });
    let Some(first) = letters.next() else {
        return most;
    };
    // A drop cap or the letter over a part of an index, unless it starts small capitals.
    let alone = letters.next().is_some_and(|next| next < first);
    let second = text.chars().skip_while(|c| !c.is_alphabetic()).nth(1);
    let capitals = second.is_some_and(char::is_uppercase) && !text.contains(char::is_lowercase);
    if alone && !capitals {
        most
    } else {
        most.max(first)
    }
}

/// The page rotation under which the glyph would be upright; `None` when it is slanted. A few
/// degrees, as on a scanned page, do not count.
fn upright(g: &Glyph) -> Option<Rotation> {
    let (a, b) = (g.matrix.a, g.matrix.b);
    if a.abs() > 10. * b.abs() {
        Some(if a > 0. { Rotation::R0 } else { Rotation::R180 })
    } else if b.abs() > 10. * a.abs() {
        Some(if b > 0. {
            Rotation::R90
        } else {
            Rotation::R270
        })
    } else {
        None
    }
}

pub(crate) fn is_turned(g: &Glyph, page: &Page) -> bool {
    upright(g) != Some(page.rotate())
}

/// Groups each set of glyphs, those of each direction on their own: layout analysis reads turned
/// text as a column of single letters. Each set's first layout is of its upright text.
pub(crate) fn group(
    content: &PageContent,
    page: &Page,
    params: &Params,
    sets: &[Vec<usize>],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Vec<Layout>>, Error> {
    let mut out: Vec<Vec<Layout>> = sets.iter().map(|_| Vec::new()).collect();
    let mut directions = vec![Some(page.rotate())];
    for g in content.glyphs.iter().filter(|g| !g.hidden) {
        let d = upright(g);
        if !directions.contains(&d) {
            directions.push(d);
        }
    }
    for d in directions {
        let facing = |g: &usize| {
            let glyph = content.glyphs.get(*g);
            glyph.is_some_and(|g| !g.hidden && upright(g) == d)
        };
        let sets = sets.iter().map(|s| s.iter().copied().filter(facing));
        let Some(d) = d else {
            for (out, set) in out.iter_mut().zip(sets) {
                out.push(slanted(content, set));
            }
            continue;
        };
        let sets: Vec<Vec<usize>> = sets.map(Iterator::collect).collect();
        let (layouts, found) = pdfminer::analyze_sets(content, page.media_box(), d, &sets, params)?;
        add_diagnostics(diagnostics, found);
        for (out, mut layout) in out.iter_mut().zip(layouts) {
            add_diagnostics(diagnostics, std::mem::take(&mut layout.diagnostics));
            out.push(layout);
        }
    }
    Ok(out)
}

/// Slanted text, a block for each run of glyphs drawn one after the other along its slant.
fn slanted(content: &PageContent, glyphs: impl Iterator<Item = usize>) -> Layout {
    let mut blocks: Vec<Block> = Vec::new();
    let mut last: Option<&Glyph> = None;
    for i in glyphs {
        let Some(g) = content.glyphs.get(i) else {
            continue;
        };
        let follows = last.replace(g).is_some_and(|l| follows(l, g));
        match blocks.last_mut().and_then(|b| b.lines.last_mut()) {
            Some(line) if follows => {
                line.text.push_str(&g.text);
                line.glyphs.push(i);
            }
            _ => blocks.push(Block {
                bbox: g.bbox,
                orientation: Orientation::Horizontal,
                text: String::new(),
                lines: vec![Line {
                    bbox: g.bbox,
                    orientation: Orientation::Horizontal,
                    text: g.text.clone(),
                    words: Vec::new(),
                    glyphs: vec![i],
                }],
            }),
        }
    }
    Layout {
        blocks,
        diagnostics: Vec::new(),
    }
}

/// Whether `b` starts at most a wide character after the start of `a`, on the same baseline.
fn follows(a: &Glyph, b: &Glyph) -> bool {
    let m = &a.matrix;
    let em = m.a.hypot(m.b);
    let (dx, dy) = (b.origin.x - a.origin.x, b.origin.y - a.origin.y);
    let along = (dx * m.a + dy * m.b) / em;
    let across = (dy * m.a - dx * m.b) / em;
    along > 0. && along < 1.5 * em && across.abs() < 0.5 * em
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

/// The page's visible text in reading order: one item per layout block, but fewer where a wrapped
/// line goes on in the next block, and more where a heading is set tight against other text. `bold` tells which of the page's fonts are; without it, the page is
/// tagged and its headings are not looked for. The second value counts the characters in wide lines.
pub(crate) fn text_items(
    content: &PageContent,
    page: &Page,
    params: &Params,
    bold: Option<&[bool]>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(Vec<Item>, Sizes), Error> {
    let all = (0..content.glyphs.len()).collect();
    let layouts = group(content, page, params, &[all], diagnostics)?;
    let body = main_size(&sizes(content));
    let fonts = bold.unwrap_or_default();
    let set = |line| {
        let glyphs = || shown(line, content);
        let size = title_size(glyphs(), &line.text);
        let whole = is_bold(glyphs(), fonts);
        let edge = |g: Option<&Glyph>| !whole && g.is_some_and(|g| is_bold([g], fonts));
        SetLine {
            line,
            style: Style::new(&line.text, size, whole, body),
            size,
            bold: whole,
            starts_bold: edge(glyphs().next()),
            ends_bold: edge(glyphs().last()),
        }
    };
    let same = |a: &SetLine, b: &SetLine| a.continues(b, bold.is_some());
    let mut items = Vec::new();
    let mut wide = Sizes::new();
    for (i, layout) in layouts.iter().flatten().enumerate() {
        let lines = layout.blocks.iter().flat_map(|b| &b.lines);
        for line in lines.filter(|l| wrap::is_wide(l)) {
            add(&mut wide, &count_sizes(shown(line, content)));
        }
        let all: Vec<&Line> = layout.blocks.iter().flat_map(|b| &b.lines).collect();
        let (mut found, mut start) = (Vec::new(), 0);
        let blocks = layout.blocks.iter();
        let blocks = blocks.map(|b| b.lines.iter().map(set).collect()).collect();
        for mut lines in wrap::join(blocks, content, bold.is_some()) {
            headings::keep_sentences(&mut lines);
            for part in lines.chunk_by(same) {
                let first = start;
                start += part.len();
                let Some(mut item) = text_item(part, content, page, fonts, i > 0) else {
                    continue;
                };
                if let Kind::Text { main, .. } = item.kind {
                    item.ends = Ends::new(&all, first, start - 1, main, content);
                }
                found.push(item);
            }
        }
        insert_run(&mut items, found);
    }
    Ok((items, wide))
}

/// The line's glyphs that have a size, without spaces.
pub(crate) fn shown<'a>(
    line: &'a Line,
    content: &'a PageContent,
) -> impl Iterator<Item = &'a Glyph> + Clone {
    let glyphs = line.glyphs.iter().filter_map(|g| content.glyphs.get(*g));
    glyphs.filter(|g| size(g).is_some())
}

/// How many characters there are, and how many of them are bold.
pub(crate) fn count_bold<'a>(
    glyphs: impl IntoIterator<Item = &'a Glyph>,
    bold: &[bool],
) -> (usize, usize) {
    let (mut all, mut found) = (0, 0);
    for g in glyphs {
        if size(g).is_some() {
            let n = g.text.chars().count();
            all += n;
            found += n * usize::from(bold.get(g.font).is_some_and(|b| *b));
        }
    }
    (all, found)
}

/// Whether the text is bold, but for a stray symbol from another font.
fn is_bold<'a>(glyphs: impl IntoIterator<Item = &'a Glyph>, bold: &[bool]) -> bool {
    let (all, found) = count_bold(glyphs, bold);
    all > 0 && 100 * found >= 99 * all
}

fn text_item(
    lines: &[SetLine],
    content: &PageContent,
    page: &Page,
    bold: &[bool],
    turned: bool,
) -> Option<Item> {
    let text = join_lines(lines.iter().map(|l| l.line.text.as_str()));
    if text.is_empty() {
        return None;
    }
    let glyphs = lines.iter().flat_map(|l| l.line.glyphs.iter().copied());
    let shown = || lines.iter().flat_map(|l| shown(l.line, content));
    let bold = is_bold(shown(), bold);
    // Turned text is a stamp or an axis label, never a heading.
    let (size, main) = match turned {
        true => (0, 0),
        false => (title_size(shown(), &text), main_size(&count_sizes(shown()))),
    };
    Some(Item {
        bbox: glyphs_box(content, &page.display_matrix(), glyphs),
        kind: Kind::Text {
            text,
            lines: lines.len(),
            size,
            main,
            bold,
        },
        ends: None,
    })
}

/// Each cell's text on one line.
pub(crate) fn cell_texts(
    cells: &[&Layout],
    content: &PageContent,
    page: &Page,
    params: &Params,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<String>, Error> {
    let join = |layouts: &mut dyn Iterator<Item = &Layout>| {
        let lines = layouts.flat_map(|l| &l.blocks).flat_map(|b| &b.lines);
        join_lines(lines.map(|l| l.text.as_str()).collect::<Vec<_>>())
    };
    let mut texts: Vec<String> = cells.iter().map(|l| join(&mut [*l].into_iter())).collect();
    let mut at = Vec::new();
    let mut sets = Vec::new();
    for (i, l) in cells.iter().enumerate() {
        let set: Vec<usize> = layout_glyphs(l).collect();
        let mut glyphs = set.iter().filter_map(|g| content.glyphs.get(*g));
        if glyphs.any(|g| is_turned(g, page)) {
            at.push(i);
            sets.push(set);
        }
    }
    if !sets.is_empty() {
        let layouts = group(content, page, params, &sets, diagnostics)?;
        for (i, l) in at.into_iter().zip(&layouts) {
            texts[i] = join(&mut l.iter());
        }
    }
    Ok(texts)
}

pub(crate) fn layout_glyphs(l: &Layout) -> impl Iterator<Item = usize> + '_ {
    let lines = l.blocks.iter().flat_map(|b| &b.lines);
    lines.flat_map(|l| l.glyphs.iter().copied())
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
                ends: None,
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

/// Puts items that follow each other in one place, by the box around them all.
fn insert_run(items: &mut Vec<Item>, run: Vec<Item>) {
    let boxes: Vec<_> = items.iter().map(|i| i.bbox).collect();
    let around = run.iter().filter_map(|i| i.bbox).reduce(union);
    let at = around.map_or(items.len(), |b| position(&boxes, &b));
    items.splice(at..at, run);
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
        None => boxes().rfind(|(_, b)| after(b)).map_or(0, |(i, _)| i + 1),
    }
}

/// The size of the text on a set of untagged pages: the one that at least half of the characters
/// have. Without one, only wide lines count, as the labels of charts can have more characters than
/// the text. When those are less than half, as on slides, they can be the titles, and all count.
pub(crate) fn body(drafts: &[Draft]) -> u32 {
    let (mut all, mut wide) = (Sizes::new(), Sizes::new());
    for d in drafts {
        add(&mut all, &d.sizes);
        add(&mut wide, &d.wide);
    }
    let count = |sizes: &Sizes| sizes.values().sum::<usize>();
    let (total, main) = (count(&all), main_size(&all));
    let clear = all.get(&main).is_some_and(|n| 2 * n >= total);
    if !clear && 2 * count(&wide) >= total {
        main_size(&wide)
    } else {
        main
    }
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
            path: Vec::new(),
            continues: String::new(),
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
