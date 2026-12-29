//! A port of pdfminer.six's layout analysis (`pdfminer/layout.py`, version 20260107).
//!
//! Given the same glyph boxes, [`analyze`] produces the same lines, blocks and reading order
//! as pdfminer's `LTLayoutContainer.analyze`. Words are the runs of a line's glyphs between
//! the spaces pdfminer inserts and whitespace glyphs.
//!
//! Results on a whole PDF can still differ from running pdfminer on it:
//! - glyph boxes come from `pawdf_reader`, which measures them differently;
//! - text inside form XObjects is grouped with the rest of the page, whereas pdfminer keeps
//!   it in an ungrouped figure by default;
//! - pdfminer breaks ties between equally distant blocks by memory address, so its order
//!   can change between runs; this port breaks them by creation order;
//! - `pawdf_reader` normalises a `/MediaBox` written with its corners reversed, such as
//!   `[612 792 0 0]`, whereas pdfminer keeps the corners as written, which can put every
//!   glyph off its page.
//!
//! [`Params::rejoin`] adds a step before all this, which pdfminer does not have.
//!
//! A page that hits a work or block limit gets a simpler grouping or reading order and a
//! `LayoutLimit` diagnostic. That result does not match pdfminer.
//!
//! Result boxes are in pdfminer's upright page space: the media box's lower-left corner is
//! the origin, `/Rotate` is applied, and y points up. On rotated or shifted pages they differ
//! from [`Glyph::bbox`](pawdf_reader::Glyph::bbox).
//!
//! `/ActualText` is not applied. Glyph indices together with
//! [`PageContent::marked_contents`] let callers apply it.
//!
//! The port is distributed under pdfminer.six's MIT license as well; see `LICENSE-pdfminer`
//! in this crate.

mod apart;
mod blocks;
mod input;
mod lines;
mod order;
mod plane;

use std::borrow::Cow;

use pawdf_reader::{
    Diagnostic, DiagnosticKind, Location, Matrix, PageContent, Point, Rect, Rotation,
};

use blocks::RawBlock;
use input::Char;
use lines::RawLine;
use plane::{OverBudget, Plane, Work};

use crate::{Block, Error, Layout};

/// Grid-cell visits, object scans and member copies allowed per page. The four real PDFs
/// used for validation peak at about 170,000 (pdfminer.six, measured 2026-11-02).
const MAX_WORK: u64 = 1 << 23;

/// Blocks per page above which reading order falls back to `getkey` order: grouping holds a
/// heap of all block pairs, so time and memory grow with the square. The four real PDFs used
/// for validation peak at 326.
const MAX_BLOCKS: usize = 1024;

/// pdfminer's `LAParams`, without `all_texts`: form XObject text is always grouped.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// Two glyphs whose overlap exceeds this fraction of the smaller height (width for
    /// vertical text) can share a line.
    pub line_overlap: f64,
    /// Two glyphs closer than this multiple of the wider glyph's width can share a line.
    pub char_margin: f64,
    /// Two lines closer than this multiple of the line height can share a block.
    pub line_margin: f64,
    /// A gap wider than this multiple of a glyph's larger dimension inserts a space.
    pub word_margin: f64,
    /// How much horizontal (-1.0) versus vertical (+1.0) position decides block order, within
    /// [-1, 1]. `None` sorts blocks by their lower-left corner instead.
    pub boxes_flow: Option<f64>,
    /// Whether vertical lines are detected.
    pub detect_vertical: bool,
    /// Whether words drawn apart from their line go back into it, which pdfminer does not do.
    /// Programs that make PDF from HTML can draw emphasised words and links after all other text.
    pub rejoin: bool,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            line_overlap: 0.5,
            char_margin: 2.0,
            line_margin: 0.5,
            word_margin: 0.1,
            boxes_flow: Some(0.5),
            detect_vertical: false,
            rejoin: false,
        }
    }
}

impl Params {
    /// Checks the settings, as every function that takes them does.
    pub fn validate(&self) -> Result<(), Error> {
        let checks = [
            ("line_overlap", self.line_overlap.is_finite()),
            ("char_margin", self.char_margin.is_finite()),
            ("line_margin", self.line_margin.is_finite()),
            ("word_margin", self.word_margin.is_finite()),
            (
                "boxes_flow",
                self.boxes_flow.is_none_or(|f| (-1.0..=1.0).contains(&f)),
            ),
        ];
        match checks.iter().find(|(_, ok)| !ok) {
            Some((name, _)) => Err(Error::InvalidParam { name }),
            None => Ok(()),
        }
    }
}

/// Groups a page's glyphs into blocks, lines and words, in reading order.
///
/// `media_box` and `rotate` are the page's, as from [`Page`](pawdf_reader::Page). Hidden
/// glyphs (optional content that is off) are left out; invisible text is kept.
pub fn analyze(
    content: &PageContent,
    media_box: Rect,
    rotate: Rotation,
    params: &Params,
) -> Result<Layout, Error> {
    params.validate()?;
    let mut diagnostics = Vec::new();
    let (m, bound) = input::page_space(media_box, rotate);
    let chars = input::select(content, &m, &mut diagnostics);
    Ok(group(&chars, bound, params, diagnostics))
}

/// Groups the glyphs in each region on their own, so text from neighbouring regions never
/// shares a line. Returns one [`Layout`] per region, in the order given.
///
/// Regions are in display space: `display` is the page's
/// [`display_matrix`](pawdf_reader::Page::display_matrix), so the origin is the top-left of
/// the rotated crop box and y points down, in points. A box from an image rendered at `dpi`
/// maps to it by dividing by `dpi / 72`. Corners may come in either order. A glyph belongs to
/// a region when its box's centre is inside it; the right and bottom edges are excluded, so
/// regions that share an edge never share a glyph.
///
/// Result boxes are in pdfminer's upright page space, as for [`analyze`], not in display
/// space. Hidden glyphs are left out; invisible text is kept.
pub fn analyze_regions(
    content: &PageContent,
    media_box: Rect,
    rotate: Rotation,
    display: &Matrix,
    regions: &[Rect],
    params: &Params,
) -> Result<Vec<Layout>, Error> {
    params.validate()?;
    let finite = |r: &Rect| [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite());
    if !regions.iter().all(finite) {
        return Err(Error::InvalidParam { name: "regions" });
    }
    let centres: Vec<_> = content
        .glyphs
        .iter()
        .map(|g| centre(display, &g.bbox))
        .collect();
    // ponytail: every region scans every glyph, O(regions × glyphs); index glyphs if pages
    // with thousands of cells get slow.
    let sets: Vec<Vec<usize>> = regions
        .iter()
        .map(|r| {
            let r = Rect::from_corners(r.x0, r.y0, r.x1, r.y1);
            (0..centres.len())
                .filter(|&g| {
                    let p = centres[g];
                    (r.x0..r.x1).contains(&p.x) && (r.y0..r.y1).contains(&p.y)
                })
                .collect()
        })
        .collect();
    let (layouts, read) = analyze_sets(content, media_box, rotate, &sets, params)?;
    Ok(layouts
        .into_iter()
        .map(|mut l| {
            l.diagnostics.splice(0..0, read.iter().cloned());
            l
        })
        .collect())
}

/// Groups each set of glyph indices on its own, one [`Layout`] per set, with boxes as for
/// [`analyze`]. Indices of hidden glyphs, of non-finite boxes, or past the page's glyphs are left
/// out. Diagnostics from selecting the page's glyphs are returned once, not in each layout.
pub fn analyze_sets(
    content: &PageContent,
    media_box: Rect,
    rotate: Rotation,
    sets: &[Vec<usize>],
    params: &Params,
) -> Result<(Vec<Layout>, Vec<Diagnostic>), Error> {
    params.validate()?;
    Ok(Selected::new(content, media_box, rotate).sets(sets, params))
}

/// A page's selected glyphs, so that table detection selects them only once.
pub(crate) struct Selected<'a> {
    chars: Vec<Char<'a>>,
    bound: Rect,
    glyphs: usize,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Selected<'a> {
    pub(crate) fn new(content: &'a PageContent, media_box: Rect, rotate: Rotation) -> Self {
        let (m, bound) = input::page_space(media_box, rotate);
        let mut diagnostics = Vec::new();
        let chars = input::select(content, &m, &mut diagnostics);
        Selected {
            chars,
            bound,
            glyphs: content.glyphs.len(),
            diagnostics,
        }
    }

    /// The glyph indices of each word [`analyze`] would find, in no particular order, without
    /// building blocks, reading order or text.
    pub(crate) fn words(&mut self, params: &Params) -> Vec<Vec<usize>> {
        words(&self.chars, params, &mut self.diagnostics)
    }

    pub(crate) fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }

    /// As [`analyze_sets`].
    pub(crate) fn sets(
        self,
        sets: &[Vec<usize>],
        params: &Params,
    ) -> (Vec<Layout>, Vec<Diagnostic>) {
        let mut at = vec![None; self.glyphs];
        for (i, c) in self.chars.iter().enumerate() {
            at[c.glyph] = Some(i);
        }
        let mut idx: Vec<usize> = Vec::new();
        let mut inside = Vec::new();
        let layouts = sets
            .iter()
            .map(|set| {
                idx.clear();
                idx.extend(set.iter().filter_map(|&g| *at.get(g)?));
                idx.sort_unstable();
                idx.dedup();
                inside.clear();
                inside.extend(idx.iter().map(|&i| self.chars[i].clone()));
                group(&inside, self.bound, params, Vec::new())
            })
            .collect();
        (layouts, self.diagnostics)
    }
}

fn words(chars: &[Char], params: &Params, diagnostics: &mut Vec<Diagnostic>) -> Vec<Vec<usize>> {
    let chars = &*ordered(chars, params, diagnostics);
    raw_lines(chars, params)
        .iter()
        .flat_map(|l| lines::word_runs(l, chars))
        .map(|run| run.map(|c| c.glyph).collect())
        .collect()
}

/// Halves before adding, so corners near `f64::MAX` don't overflow.
pub(crate) fn centre(display: &Matrix, b: &Rect) -> Point {
    display.apply(Point {
        x: b.x0 * 0.5 + b.x1 * 0.5,
        y: b.y0 * 0.5 + b.y1 * 0.5,
    })
}

/// The glyphs in the order that lines are built from.
fn ordered<'a, 'c>(
    chars: &'c [Char<'a>],
    params: &Params,
    diagnostics: &mut Vec<Diagnostic>,
) -> Cow<'c, [Char<'a>]> {
    if !params.rejoin {
        return Cow::Borrowed(chars);
    }
    match apart::rejoin(chars, &mut Work::new(MAX_WORK)) {
        Ok(Some(new)) => Cow::Owned(new),
        Ok(None) => Cow::Borrowed(chars),
        Err(OverBudget) => {
            diagnostics.push(limit());
            Cow::Borrowed(chars)
        }
    }
}

fn group(chars: &[Char], bound: Rect, params: &Params, mut diagnostics: Vec<Diagnostic>) -> Layout {
    let chars = &*ordered(chars, params, &mut diagnostics);
    let lines = raw_lines(chars, params);
    let mut work = Work::new(MAX_WORK);
    // A lone line that can't exhaust the budget is a block of its own: most table cells, so
    // skip building the plane and the reading order for them.
    let raw = if lines.is_empty() || (lines.len() == 1 && Plane::fits_one(bound, MAX_WORK)) {
        one_block_per_line(&lines)
    } else {
        match blocks::group_textlines(&lines, bound, params, &mut work) {
            Ok(mut raw) => {
                order::order_blocks(&mut raw, bound, params, &mut work, &mut diagnostics);
                raw
            }
            Err(OverBudget) => {
                diagnostics.push(limit());
                let mut raw = one_block_per_line(&lines);
                order::getkey_order(&mut raw);
                raw
            }
        }
    };
    let blocks = raw.iter().map(|b| finish_block(b, &lines, chars)).collect();
    Layout {
        blocks,
        diagnostics,
    }
}

fn raw_lines(chars: &[Char], params: &Params) -> Vec<RawLine> {
    lines::group_objects(chars, params)
        .into_iter()
        .filter(|l| !lines::is_empty_line(l, chars))
        .collect()
}

pub(crate) fn limit() -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::LayoutLimit,
        location: Location::File(0),
    }
}

fn one_block_per_line(lines: &[RawLine]) -> Vec<RawBlock> {
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| RawBlock {
            bbox: l.bbox,
            orientation: l.orientation,
            lines: vec![i],
        })
        .collect()
}

fn finish_block(b: &RawBlock, lines: &[RawLine], chars: &[Char]) -> Block {
    let lines: Vec<_> = b
        .lines
        .iter()
        .map(|&i| lines::finish_line(&lines[i], chars))
        .collect();
    Block {
        bbox: b.bbox,
        orientation: b.orientation,
        text: lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(text: &'static str, glyph: usize, x: f64, y: f64, size: f64) -> Char<'static> {
        Char {
            bbox: Rect {
                x0: x,
                y0: y,
                x1: x + size,
                y1: y + size,
            },
            glyph,
            text,
        }
    }

    fn square(side: f64) -> Rect {
        Rect {
            x0: 0.,
            y0: 0.,
            x1: side,
            y1: side,
        }
    }

    #[test]
    fn words_only_path_finds_the_words_of_analyze() {
        // Two columns, an inserted space, a space glyph, a blank line, a flat glyph and a
        // vertical run.
        let mut chars = vec![
            ch("a", 0, 0., 200., 10.),
            ch("b", 1, 11., 200., 10.),
            ch("c", 2, 25., 200., 10.),
            ch(" ", 3, 36., 200., 10.),
            ch("d", 4, 47., 200., 10.),
            ch("e", 5, 200., 200., 10.),
            ch(" ", 6, 0., 150., 10.),
            ch("f", 7, 0., 100., 0.),
            ch("g", 8, 100., 60., 10.),
            ch("h", 9, 100., 49., 10.),
        ];
        chars.push(ch("i", 10, 0., 200., 10.));
        // Goes on after "e".
        chars.push(ch("j", 11, 210., 200., 10.));
        for (detect_vertical, rejoin) in [(false, false), (true, false), (false, true)] {
            let params = Params {
                detect_vertical,
                rejoin,
                ..Params::default()
            };
            let mut want: Vec<Vec<usize>> = group(&chars, square(300.), &params, Vec::new())
                .blocks
                .into_iter()
                .flat_map(|b| b.lines)
                .flat_map(|l| l.words)
                .map(|w| w.glyphs)
                .collect();
            let mut got = words(&chars, &params, &mut Vec::new());
            want.sort();
            got.sort();
            assert_eq!(got, want, "detect_vertical={detect_vertical}");
            assert_eq!(got.contains(&vec![5, 11]), rejoin);
        }
    }

    #[test]
    fn a_page_with_too_many_pieces_keeps_their_order() {
        let rows = [ch("a", 0, 0., 20., 10.), ch("b", 0, 0., 0., 10.)];
        let chars: Vec<Char> = rows.into_iter().cycle().take(6000).collect();
        let on = Params {
            rejoin: true,
            ..Params::default()
        };
        let mut diagnostics = Vec::new();
        assert_eq!(ordered(&chars, &on, &mut diagnostics).len(), 6000);
        assert_eq!(diagnostics, [limit()]);
        words(&chars, &on, &mut diagnostics);
        assert_eq!(diagnostics.len(), 2);
    }

    #[test]
    fn one_line_is_one_block() {
        let chars = [ch("a", 0, 0., 0., 10.), ch("b", 1, 11., 0., 10.)];
        let layout = group(&chars, square(300.), &Params::default(), Vec::new());
        assert!(layout.diagnostics.is_empty());
        let [block] = layout.blocks.as_slice() else {
            panic!("{layout:?}");
        };
        assert_eq!(block.text, "ab");
        assert_eq!(block.bbox, block.lines[0].bbox);
    }

    #[test]
    fn one_huge_line_still_hits_the_work_limit() {
        let chars = [ch("a", 0, 0., 0., 1e5)];
        let layout = group(&chars, square(1e5), &Params::default(), Vec::new());
        assert_eq!(layout.diagnostics, [limit()]);
        assert_eq!(layout.blocks.len(), 1);
    }

    #[test]
    fn two_close_lines_are_one_block() {
        let chars = [ch("a", 0, 0., 12., 10.), ch("b", 1, 0., 0., 10.)];
        let layout = group(&chars, square(300.), &Params::default(), Vec::new());
        let texts: Vec<_> = layout.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["a\nb"]);
    }

    #[test]
    fn a_zero_size_page_still_hits_the_work_limit() {
        for (width, height) in [(0., 3e7), (3e7, 0.)] {
            let bound = Rect {
                x0: 0.,
                y0: 0.,
                x1: width,
                y1: height,
            };
            // The glyph starts below and left of the page, so it crosses the side with no length.
            let chars = [ch("a", 0, -100., -100., 2e7)];
            let layout = group(&chars, bound, &Params::default(), Vec::new());
            assert_eq!(layout.diagnostics, [limit()], "{width} x {height}");
        }
    }
}
