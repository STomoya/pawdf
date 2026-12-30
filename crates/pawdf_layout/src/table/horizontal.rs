//! Tables drawn with horizontal lines only. The lines tell where a table is; its columns are the
//! vertical gaps that no text of its body crosses.

use pawdf_reader::{Diagnostic, Matrix, PageContent, Rect, Rotation};

use super::ruled::Edge;
use super::{Grid, GridCell, centres, overlaps, union};
use crate::pdfminer::{Params, Selected};
use crate::{Layout, Line, upright};

/// Steps allowed per page: a line against each width, and a glyph or vertical line against each
/// strip. 100 strips and 10^4 glyphs need 10^6.
const MAX_WORK: usize = 1 << 23;
/// Glyphs allowed in the strips of a page, counted again for each strip they are in. A page of 10^4
/// inside 20 pairs of lines has 2 × 10^5.
const MAX_PLACED: usize = 1 << 18;
/// Cells allowed per page. A 100 × 100 table has 10^4.
const MAX_CELLS: usize = 1 << 20;
/// The shortest line of a table, in points.
const MIN_LENGTH: f64 = 50.;
/// How far apart the ends of a table's lines may be, in points.
const SAME_END: f64 = 5.;
/// How far text and vertical lines may stand out from the lines and still be between them.
const OUTSIDE: f64 = 3.;
/// The narrowest gap between columns, in line heights.
const COLUMN_GAP: f64 = 0.5;

/// Too much work for one page.
pub(super) struct Limit;

/// A table's grid, and the glyphs of each of its cells.
pub(super) type Found = (Grid, Vec<Vec<usize>>);

/// The area between two neighbouring lines.
struct Strip<'a> {
    bbox: Rect,
    /// Lines of text side by side, top to bottom.
    rows: Vec<Vec<&'a Line>>,
}

/// A table's row: its pieces of text left to right, and where they start and end down the page.
struct Row {
    pieces: Vec<Piece>,
    y0: f64,
    y1: f64,
}

struct Piece {
    x0: f64,
    x1: f64,
    glyphs: Vec<usize>,
}

/// Neighbouring strips, top to bottom, wherever three lines or more have the same ends. One with
/// a vertical line in it is left out and ends the run.
pub(super) fn strips(h: &[Edge], v: &[Edge]) -> Result<Vec<Vec<Rect>>, Limit> {
    let mut work = 0;
    let mut alike: Vec<Vec<&Edge>> = Vec::new();
    for e in h.iter().filter(|e| e.end - e.start >= MIN_LENGTH) {
        charge(&mut work, alike.len())?;
        let same = |g: &&mut Vec<&Edge>| {
            (g[0].start - e.start).abs() <= SAME_END && (g[0].end - e.end).abs() <= SAME_END
        };
        match alike.iter_mut().find(same) {
            Some(g) => g.push(e),
            None => alike.push(vec![e]),
        }
    }
    let mut runs = Vec::new();
    for g in alike.iter().filter(|g| g.len() >= 3) {
        charge(&mut work, g.len().saturating_mul(v.len()))?;
        let mut run = Vec::new();
        for w in g.windows(2) {
            let bbox = Rect {
                x0: g[0].start,
                y0: w[0].pos,
                x1: g[0].end,
                y1: w[1].pos,
            };
            let crossed = v.iter().any(|v| {
                (bbox.x0 - OUTSIDE..=bbox.x1 + OUTSIDE).contains(&v.pos)
                    && v.start < bbox.y1 - 1.
                    && v.end > bbox.y0 + 1.
            });
            if crossed {
                runs.push(std::mem::take(&mut run));
            } else {
                run.push(bbox);
            }
        }
        runs.push(run);
    }
    runs.retain(|r| !r.is_empty());
    Ok(runs)
}

fn charge(work: &mut usize, steps: usize) -> Result<(), Limit> {
    *work = work.saturating_add(steps);
    if *work > MAX_WORK { Err(Limit) } else { Ok(()) }
}

/// The tables in the strips. Turned text is in none.
pub(super) fn tables(
    content: &PageContent,
    display: &Matrix,
    rotate: Rotation,
    runs: &[Vec<Rect>],
    selected: &Selected,
    params: &Params,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Found>, Limit> {
    let areas: Vec<Rect> = runs.iter().flatten().copied().collect();
    let mut sets = vec![Vec::new(); areas.len()];
    charge(&mut 0, areas.len().saturating_mul(content.glyphs.len()))?;
    let mut placed = 0;
    for (i, p) in centres(content, display).into_iter().enumerate() {
        let Some(p) = p.filter(|_| upright(&content.glyphs[i]) == Some(rotate)) else {
            continue;
        };
        let holds =
            |a: &Rect| a.x0 - OUTSIDE <= p.x && p.x <= a.x1 + OUTSIDE && a.y0 <= p.y && p.y < a.y1;
        for (s, _) in areas.iter().enumerate().filter(|(_, a)| holds(a)) {
            sets[s].push(i);
            placed += 1;
        }
        if placed > MAX_PLACED {
            return Err(Limit);
        }
    }
    let layouts = selected.sets(&sets, params);
    diagnostics.extend(layouts.iter().flat_map(|l| l.diagnostics.iter().cloned()));
    let mut strips = areas.iter().zip(&layouts).map(|(&bbox, layout)| Strip {
        bbox,
        rows: rows(layout),
    });
    let mut out: Vec<Found> = Vec::new();
    let mut cells = 0;
    for run in runs {
        let run: Vec<Strip> = strips.by_ref().take(run.len()).collect();
        for part in run.chunk_by(|a, b| a.is_tabular() && b.is_tabular()) {
            let Some(found) = table(part, content, display, &mut cells)? else {
                continue;
            };
            if !out.iter().any(|(g, _)| overlaps(&g.bbox, &found.0.bbox)) {
                out.push(found);
            }
        }
    }
    Ok(out)
}

fn rows(layout: &Layout) -> Vec<Vec<&Line>> {
    let lines = layout.blocks.iter().flat_map(|b| &b.lines);
    let mut lines: Vec<&Line> = lines.filter(|l| !l.text.trim().is_empty()).collect();
    let middle = |l: &Line| l.bbox.y0 * 0.5 + l.bbox.y1 * 0.5;
    lines.sort_by(|a, b| middle(b).total_cmp(&middle(a)));
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for l in lines {
        let beside = |o: &&Line| {
            let shared = o.bbox.y1.min(l.bbox.y1) - o.bbox.y0.max(l.bbox.y0);
            shared >= 0.5 * (o.bbox.y1 - o.bbox.y0).min(l.bbox.y1 - l.bbox.y0)
        };
        match rows.last_mut() {
            Some(r) if r.iter().all(beside) => r.push(l),
            _ => rows.push(vec![l]),
        }
    }
    rows
}

impl Strip<'_> {
    /// Rows with several pieces of text.
    fn split_rows(&self) -> usize {
        self.rows.iter().filter(|r| r.len() > 1).count()
    }

    fn is_tabular(&self) -> bool {
        let split = self.split_rows();
        split > 0 && 2 * split >= self.rows.len()
    }
}

/// `None` when the text does not stand in clear columns.
fn table(
    strips: &[Strip],
    content: &PageContent,
    display: &Matrix,
    cells: &mut usize,
) -> Result<Option<Found>, Limit> {
    let count: usize = strips.iter().map(|s| s.rows.len()).sum();
    let split: usize = strips.iter().map(Strip::split_rows).sum();
    // Two wide pieces side by side are prose in columns.
    let is_prose = |r: &&Vec<&Line>| r.iter().filter(|l| l.is_wide()).count() > 1;
    let prose = strips.iter().flat_map(|s| &s.rows).filter(is_prose).count();
    if !strips.iter().all(Strip::is_tabular) || split < 3 || 4 * prose >= count {
        return Ok(None);
    }
    let Some(height) = text_height(strips, content, display) else {
        return Ok(None);
    };
    let gap = COLUMN_GAP * height;
    let rows: Option<Vec<Vec<Row>>> = strips
        .iter()
        .map(|s| s.rows.iter().map(|r| row(r, content, display, gap)))
        .map(Iterator::collect)
        .collect();
    let Some(rows) = rows else { return Ok(None) };
    let Some((first, below)) = rows.split_first() else {
        return Ok(None);
    };
    // A title over several columns hides the gaps between them, so a header does not decide.
    let largest = below.iter().max_by_key(|r| r.len());
    let gaps = match largest {
        _ if 2 * first.len() > count => gaps(first.iter(), gap),
        Some(body) if body.len() > 2 => gaps(body.iter(), gap),
        _ => gaps(below.iter().flatten(), gap),
    };
    let cols = gaps.len() + 1;
    if cols < 3 {
        return Ok(None);
    }
    *cells = cells.saturating_add(cols.saturating_mul(count));
    if *cells > MAX_CELLS {
        return Err(Limit);
    }
    let (first, last) = (&strips[0].bbox, &strips[strips.len() - 1].bbox);
    let mut xs = vec![first.x0];
    xs.extend(gaps.iter().map(|(a, b)| a * 0.5 + b * 0.5));
    xs.push(first.x1);
    let mut ys = Vec::new();
    for (s, rows) in strips.iter().zip(&rows) {
        ys.push(s.bbox.y0);
        ys.extend(rows.windows(2).map(|w| w[0].y1 * 0.5 + w[1].y0 * 0.5));
    }
    ys.push(last.y1);
    let rising = |b: &[f64]| b.windows(2).all(|w| w[0] < w[1]);
    if !rising(&xs) || !rising(&ys) {
        return Ok(None);
    }
    let mut grid = Grid {
        bbox: union(first, last),
        cells: Vec::new(),
        xs,
        ys,
    };
    let mut sets = Vec::new();
    let (mut spanned, mut lone) = (0, 0);
    for (i, r) in rows.into_iter().flatten().enumerate() {
        let Some(places) = places(r.pieces, &gaps, &grid.xs) else {
            return Ok(None);
        };
        spanned += usize::from(places.iter().any(|p| p.1 > 1));
        lone += usize::from(places.iter().filter(|p| !p.2.is_empty()).count() == 1);
        for (col, span, glyphs) in places {
            grid.cells.push(GridCell {
                rect: Rect {
                    x0: grid.xs[col],
                    y0: grid.ys[i],
                    x1: grid.xs[col + span],
                    y1: grid.ys[i + 1],
                },
                row: i,
                col,
                row_span: 1,
                col_span: span,
            });
            sets.push(glyphs);
        }
    }
    let clear = 4 * spanned <= count && 2 * lone < count;
    Ok(clear.then_some((grid, sets)))
}

/// The box of a glyph in display space, if it shows something.
fn shown(content: &PageContent, display: &Matrix, glyph: usize) -> Option<Rect> {
    let g = content.glyphs.get(glyph)?;
    let b = display.transform_rect(g.bbox);
    (super::finite(&b) && !g.text.trim().is_empty()).then_some(b)
}

/// The middle height of the glyphs.
fn text_height(strips: &[Strip], content: &PageContent, display: &Matrix) -> Option<f64> {
    let lines = strips.iter().flat_map(|s| s.rows.iter().flatten());
    let boxes = lines.flat_map(|l| &l.glyphs);
    let boxes = boxes.filter_map(|&g| shown(content, display, g));
    let mut heights: Vec<f64> = boxes.map(|b| b.y1 - b.y0).collect();
    heights.sort_by(f64::total_cmp);
    let middle = heights.get(heights.len() / 2).copied();
    middle.filter(|&h| h.is_finite() && h > 0.)
}

/// The pieces of a row, at least `gap` apart. A space goes with the piece it stands in.
fn row(lines: &[&Line], content: &PageContent, display: &Matrix, gap: f64) -> Option<Row> {
    let glyphs = lines.iter().flat_map(|l| &l.glyphs).copied();
    let (mut ink, mut spaces) = (Vec::new(), Vec::new());
    for g in glyphs {
        match shown(content, display, g) {
            Some(b) => ink.push((b, g)),
            None => spaces.push(g),
        }
    }
    ink.sort_by(|a, b| a.0.x0.total_cmp(&b.0.x0));
    let (first, _) = ink.first()?;
    let (mut y0, mut y1) = (first.y0, first.y1);
    let mut pieces: Vec<Piece> = Vec::new();
    for (b, g) in ink {
        (y0, y1) = (y0.min(b.y0), y1.max(b.y1));
        match pieces.last_mut() {
            Some(p) if b.x0 - p.x1 < gap => {
                p.x1 = p.x1.max(b.x1);
                p.glyphs.push(g);
            }
            _ => pieces.push(Piece {
                x0: b.x0,
                x1: b.x1,
                glyphs: vec![g],
            }),
        }
    }
    for g in spaces {
        let Some(space) = content.glyphs.get(g) else {
            continue;
        };
        let x = crate::pdfminer::centre(display, &space.bbox).x;
        let after = pieces.partition_point(|p| p.x0 <= x);
        if let Some(p) = pieces[..after].last_mut().filter(|p| x <= p.x1) {
            p.glyphs.push(g);
        }
    }
    Some(Row { pieces, y0, y1 })
}

/// Where no text of these rows is, between their first and last column.
fn gaps<'a>(rows: impl Iterator<Item = &'a Row>, min: f64) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = rows
        .flat_map(|r| r.pieces.iter().map(|p| (p.x0, p.x1)))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut end = f64::INFINITY;
    for (x0, x1) in spans {
        if x0 - end >= min {
            out.push((end, x0));
        }
        end = if end.is_finite() { end.max(x1) } else { x1 };
    }
    out
}

/// The first column, the columns spanned and the glyphs of each cell of a row, empty ones too.
/// `None` when two of them would share a place.
fn places(
    pieces: Vec<Piece>,
    gaps: &[(f64, f64)],
    xs: &[f64],
) -> Option<Vec<(usize, usize, Vec<usize>)>> {
    let cols = gaps.len() + 1;
    let mut out: Vec<(usize, usize, Vec<usize>)> = Vec::new();
    let mut next = 0;
    for p in pieces {
        // The gaps it runs across: those starting after it starts and ending before it ends.
        let from = gaps.partition_point(|g| g.0 <= p.x0);
        let to = gaps.partition_point(|g| g.1 < p.x1);
        let (col, span) = if from < to {
            (from, to - from + 1)
        } else {
            let middle = p.x0 * 0.5 + p.x1 * 0.5;
            (super::slot(xs, middle), 1)
        };
        match out.last_mut() {
            Some(last) if col < next => {
                if (last.0, last.1) != (col, span) || span > 1 {
                    return None;
                }
                last.2.extend(p.glyphs);
            }
            _ => {
                out.extend((next..col).map(|c| (c, 1, Vec::new())));
                out.push((col, span, p.glyphs));
                next = col + span;
            }
        }
    }
    out.extend((next..cols).map(|c| (c, 1, Vec::new())));
    Some(out)
}
