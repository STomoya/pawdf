//! Puts words drawn apart from their line back into it. Not part of pdfminer.
//!
//! Programs that make PDF from HTML paint some elements after all other text (CSS 2.2, appendix
//! E), so the glyphs of one line do not follow each other.

use pawdf_reader::Rect;

use super::input::{Char, cmp_f64};
use super::lines::height;
use super::plane::{OverBudget, Work};

/// How far apart glyphs are at most to touch, in text heights. pdfminer sees a space from about
/// here on.
const TOUCH: f64 = 0.1;

/// The smallest height of a piece next to text of height 1.
const SAME_HEIGHT: f64 = 0.8;

/// How far the middles of two pieces on a row are apart at most, in text heights.
const SAME_ROW: f64 = 0.25;

fn middle(r: &Rect) -> f64 {
    r.y0 * 0.5 + r.y1 * 0.5
}

fn larger(a: &Rect, b: &Rect) -> f64 {
    height(a).max(height(b))
}

fn overlap_in_height(a: &Rect, b: &Rect) -> bool {
    a.y0 < b.y1 && b.y0 < a.y1
}

/// Whether `b`, drawn right after `a`, is next to it on either side, or a mark above or below it.
fn goes_on(a: &Rect, b: &Rect) -> bool {
    let gap = (b.x0 - a.x1).max(a.x0 - b.x1);
    overlap_in_height(a, b) && gap <= TOUCH * larger(a, b)
}

/// Whether text on this row that starts with `b` fits right after text that ends with `a`.
fn touches(a: &Rect, b: &Rect) -> bool {
    let size = larger(a, b);
    let smaller = height(a).min(height(b));
    smaller >= SAME_HEIGHT * size && (b.x0 - a.x1).abs() <= TOUCH * size
}

/// The glyphs in the order they are read in where a piece of a line was drawn at another time;
/// `None` when there is nothing to move.
pub(crate) fn rejoin<'a>(
    chars: &[Char<'a>],
    work: &mut Work,
) -> Result<Option<Vec<Char<'a>>>, OverBudget> {
    let pieces: Vec<&[Char]> = chars.chunk_by(|a, b| goes_on(&a.bbox, &b.bbox)).collect();
    let firsts = pieces.iter().enumerate();
    let mut starts: Vec<(f64, usize, &Rect)> = firsts
        .filter_map(|(i, p)| p.first().map(|c| (middle(&c.bbox), i, &c.bbox)))
        .collect();
    starts.sort_by(|a, b| cmp_f64(a.0, b.0));

    // The piece after each one, unless there are several, and how many each one could follow.
    let mut next: Vec<Option<usize>> = vec![None; pieces.len()];
    let mut before = vec![0_usize; pieces.len()];
    for (i, piece) in pieces.iter().enumerate() {
        let Some(end) = piece.last().map(|c| &c.bbox) else {
            continue;
        };
        let row = SAME_ROW * height(end);
        let from = starts.partition_point(|s| s.0 < middle(end) - row);
        let mut found = 0;
        for (y, j, start) in starts.iter().skip(from) {
            if *y > middle(end) + row {
                break;
            }
            work.spend(1)?;
            if *j != i && touches(end, start) {
                found += 1;
                next[i] = (found == 1).then_some(*j);
                before[*j] += 1;
            }
        }
    }
    for n in &mut next {
        *n = n.filter(|j| before[*j] == 1);
    }
    if next.iter().all(Option::is_none) {
        return Ok(None);
    }

    let mut follows = vec![false; pieces.len()];
    for j in next.iter().flatten() {
        follows[*j] = true;
    }
    // Pieces drawn one after the other along a row stay so where nothing else fits in between.
    for (i, pair) in pieces.windows(2).enumerate() {
        let [Some(a), Some(b)] = [pair[0].last(), pair[1].first()].map(|c| c.map(|c| &c.bbox))
        else {
            continue;
        };
        let along = overlap_in_height(a, b) && a.x1 < b.x0;
        if along && next[i].is_none() && !follows[i + 1] {
            next[i] = Some(i + 1);
            follows[i + 1] = true;
        }
    }
    // Pieces in a circle have no first one, so each of them is tried as well.
    let heads = (0..pieces.len()).filter(|i| !follows[*i]);
    let mut done = vec![false; pieces.len()];
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for head in heads.chain(0..pieces.len()) {
        let mut row = Vec::new();
        let mut at = Some(head);
        while let Some(i) = at.filter(|i| !done[*i]) {
            done[i] = true;
            row.push(i);
            at = next[i];
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    rows.sort_by_cached_key(|row| row.iter().min().copied());
    let order = rows.iter().flatten();
    Ok(Some(order.flat_map(|i| pieces[*i]).cloned().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The letters of `text` from `(x, y)`, each 5 wide.
    fn sized(text: &'static str, x: f64, y: f64, height: f64) -> Vec<Char<'static>> {
        let letters = text.char_indices().enumerate();
        letters
            .map(|(i, (at, c))| {
                let x = x + 5. * i as f64;
                Char {
                    bbox: Rect {
                        x0: x,
                        y0: y,
                        x1: x + 5.,
                        y1: y + height,
                    },
                    glyph: 0,
                    text: &text[at..at + c.len_utf8()],
                }
            })
            .collect()
    }

    fn at(text: &'static str, x: f64, y: f64) -> Vec<Char<'static>> {
        sized(text, x, y, 10.)
    }

    fn read(pieces: &[Vec<Char<'static>>]) -> String {
        let chars = pieces.concat();
        let new = rejoin(&chars, &mut Work::new(1 << 20)).unwrap();
        new.unwrap_or(chars).iter().map(|c| c.text).collect()
    }

    #[test]
    fn word_drawn_last_goes_back_into_its_line() {
        let next = at("next line.", 0., 0.);
        let must = |x| at("MUST", x, 20.);
        let inside = [at("it ", 0., 20.), at(" be ", 35., 20.), next.clone()];
        let inside = [&inside[..], &[must(15.)]].concat();
        assert_eq!(read(&inside), "it MUST be next line.");
        let start = [at(" it be ", 20., 20.), next.clone(), must(0.)];
        assert_eq!(read(&start), "MUST it be next line.");
        let end = [at("it be ", 0., 20.), next.clone(), must(30.)];
        assert_eq!(read(&end), "it be MUSTnext line.");
        let smaller = [at("it be ", 0., 20.), next, sized("MUST", 30., 21., 8.5)];
        assert_eq!(read(&smaller), "it be MUSTnext line.");
    }

    #[test]
    fn pieces_go_where_the_first_one_was_drawn() {
        let pieces = [
            at("title ", 0., 40.),
            at("b ", 10., 20.),
            at("end", 0., 0.),
            at("a ", 0., 20.),
            at("c", 20., 20.),
        ];
        assert_eq!(read(&pieces), "title a b cend");
    }

    #[test]
    fn thin_piece_goes_back_too() {
        let mut bar = at("|", 15., 20.);
        bar[0].bbox.x1 = 15.8;
        let pieces = [at("it ", 0., 20.), at("next", 0., 0.), bar];
        assert_eq!(read(&pieces), "it |next");
    }

    #[test]
    fn narrow_gap_is_filled_too() {
        let mut i = at("i", 15., 20.);
        i[0].bbox.x1 = 17.;
        let pieces = [
            at("of ", 0., 20.),
            at(" and", 17., 20.),
            at("next", 0., 0.),
            i,
        ];
        assert_eq!(read(&pieces), "of i andnext");
    }

    #[test]
    fn wide_spaces_do_not_part_what_was_drawn_together() {
        let must_not = [at("MUST", 20., 20.), at("NOT", 45., 20.)].concat();
        let line = [at("it ", 0., 20.), at(" be", 60., 20.), at("next", 0., 0.)];
        let pieces = [&line[..], &[must_not]].concat();
        assert_eq!(read(&pieces), "it MUSTNOT benext");
        let row = [
            at("one", 30., 20.),
            at("two", 55., 20.),
            at("three", 80., 20.),
        ];
        let pieces = [&[at("Total:", 0., 20.), at("next", 0., 0.)], &row[..]].concat();
        assert_eq!(read(&pieces), "Total:onetwothreenext");
        // The word touches on one side only.
        let line = [at("it ", 0., 20.), at("be", 45., 20.), at("next", 0., 0.)];
        let pieces = [&line[..], &[at("MUST", 15., 20.)]].concat();
        assert_eq!(read(&pieces), "it MUSTbenext");
    }

    #[test]
    fn line_drawn_backwards_in_pieces_comes_together() {
        let pieces = [
            at(" end", 60., 20.),
            at("next", 0., 0.),
            at("MUST", 20., 20.),
            at("NOT", 45., 20.),
            at("it ", 5., 20.),
        ];
        assert_eq!(read(&pieces), "it MUSTNOT endnext");
    }

    #[test]
    fn piece_that_moves_does_not_take_the_next_one_along() {
        let line = [
            at("it be ", 0., 20.),
            at("next", 0., 0.),
            at("MUST", 30., 20.),
        ];
        for (why, after) in [
            ("another row", at("far", 60., 0.)),
            ("tight rows", at("low", 0., 11.)),
        ] {
            let want = format!(
                "it be MUSTnext{}",
                after.iter().map(|c| c.text).collect::<String>()
            );
            assert_eq!(read(&[&line[..], &[after]].concat()), want, "{why}");
        }
    }

    #[test]
    fn letters_drawn_from_right_to_left_keep_their_order() {
        let mut word = ["a", "b", "c", "d"].map(|c| at(c, 0., 20.)).concat();
        for (letter, x) in word.iter_mut().zip([40., 32., 24., 16.]) {
            (letter.bbox.x0, letter.bbox.x1) = (x, x + 8.);
        }
        assert_eq!(read(std::slice::from_ref(&word)), "abcd");
        // Also when something else on the page moves.
        let apart = [at("a ", 0., 0.), at("next", 0., 40.), at("b", 10., 0.)];
        let pieces = [&[word], &apart[..]].concat();
        assert_eq!(read(&pieces), "abcda bnext");
    }

    #[test]
    fn what_does_not_fit_stays() {
        let line = || [at("it ", 0., 20.), at(" be", 35., 20.), at("next", 0., 0.)].concat();
        for (why, piece) in [
            ("too far", at("XY", 17., 20.)),
            ("overlaps", at("XY", 13., 20.)),
            ("other row", at("XY", 15., 23.)),
            ("smaller", sized("XY", 15., 21., 7.)),
            ("larger", sized("XY", 15., 18., 14.)),
            (
                "two of them",
                [at("X", 15., 20.), at("next", 0., 0.), at("Y", 15.5, 20.)].concat(),
            ),
        ] {
            let want: String = line().iter().chain(&piece).map(|c| c.text).collect();
            assert_eq!(read(&[line(), piece]), want, "{why}");
        }
        // Two lines that end where one word starts.
        let lines = [at("ab ", 0., 20.), at("next", 0., 0.), at("c ", 5.5, 20.)];
        let pieces = [&lines[..], &[at("next", 0., 0.), at("XY", 15., 20.)]].concat();
        assert_eq!(read(&pieces), "ab nextc nextXY");
    }

    #[test]
    fn text_drawn_together_is_not_split() {
        // `H₂O`, and a letter where the `H` ends.
        let two = sized("2", 5., 17., 6.);
        let water = [at("H", 0., 20.), two, at("O", 10., 20.), at("next", 0., 0.)];
        let pieces = [&water[..], &[at("X", 5., 20.)]].concat();
        assert_eq!(read(&pieces), "H2OnextX");
    }

    #[test]
    fn odd_boxes_do_no_harm() {
        let mut chars = [at("ab", 0., 20.), at("next", 0., 0.), at("cd", 10., 20.)].concat();
        for (i, y1) in [20., 10., 1e300, f64::MAX, -f64::MAX]
            .into_iter()
            .enumerate()
        {
            let mut c = at("x", 5. * i as f64, 20.).remove(0);
            c.bbox.y1 = y1;
            chars.push(c.clone());
            c.bbox.x0 = -f64::MAX;
            c.bbox.x1 = f64::MAX;
            chars.push(c);
        }
        // Each starts where the other ends.
        for (x, y) in [(50., 20.), (0., -40.), (50.5, 20.)] {
            let mut c = at("|", x, y).remove(0);
            c.bbox.x1 = c.bbox.x0 + 0.5;
            chars.push(c);
        }
        let new = rejoin(&chars, &mut Work::new(1 << 20)).unwrap().unwrap();
        assert_eq!(new.len(), chars.len());
        let text: String = new.iter().map(|c| c.text).collect();
        assert!(text.starts_with("abcdnext"), "{text}");
    }

    #[test]
    fn work_is_limited() {
        let rows = vec![[at("a", 0., 20.), at("b", 0., 0.)].concat(); 50].concat();
        assert_eq!(rejoin(&rows, &mut Work::new(1000)).err(), Some(OverBudget));
        assert!(rejoin(&rows, &mut Work::new(10_000)).is_ok());
    }
}
