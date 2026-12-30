//! Builds the small PDFs the export tests read.
#![allow(dead_code)]

#[path = "../../../pawdf_reader/tests/common/mod.rs"]
mod pdf;

use pawdf_export::{Cell, Node, Options, PageExport, Table};
use pawdf_reader::Document;

/// Object number of page `i`; its content stream is the next one.
pub fn page_num(i: usize) -> usize {
    10 + 2 * i
}

/// A document of 600 × 800 pages with these contents. Resources: Helvetica `/F1`, its bold `/F2`,
/// its italic `/F3` and its bold italic `/F4`, a 64 × 64 image `/Im1` and an 8 × 8 one `/Im2`. `catalog` is added to the catalog; `extra` holds
/// objects from 100.
pub fn doc(pages: &[&str], catalog: &str, extra: &[(u32, String)]) -> Document {
    build(0, |_| (600, 800), pages, catalog, extra)
}

/// As [`doc`], with the width and height of each page.
pub fn sized(size: impl Fn(usize) -> (u32, u32), pages: &[&str]) -> Document {
    build(0, size, pages, "", &[])
}

/// As [`doc`], with pages shown turned by `rotate` degrees.
pub fn rotated(rotate: u32, pages: &[&str], catalog: &str, extra: &[(u32, String)]) -> Document {
    build(rotate, |_| (600, 800), pages, catalog, extra)
}

fn build(
    rotate: u32,
    size: impl Fn(usize) -> (u32, u32),
    pages: &[&str],
    catalog: &str,
    extra: &[(u32, String)],
) -> Document {
    let image = |side: usize| {
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {side} /Height {side} /ColorSpace /DeviceGray /BitsPerComponent 8"
        );
        pdf::stream(&dict, &vec![0; side * side])
    };
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", page_num(i)))
        .collect();
    let mut objects: Vec<(u32, Vec<u8>)> = vec![
        (
            1,
            format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into(),
        ),
        (
            2,
            format!(
                "<< /Type /Pages /Rotate {rotate} /Kids [{kids}] /Count {} >>",
                pages.len()
            )
            .into(),
        ),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
        (
            6,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
        ),
        (
            7,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique >>".to_vec(),
        ),
        (
            8,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique >>".to_vec(),
        ),
        (4, image(64)),
        (5, image(8)),
    ];
    for (i, content) in pages.iter().enumerate() {
        let n = page_num(i);
        let (width, height) = size(i);
        objects.push((
            n as u32,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {} 0 R /Resources \
                 << /Font << /F1 3 0 R /F2 6 0 R /F3 7 0 R /F4 8 0 R >> /XObject << /Im1 4 0 R /Im2 5 0 R >> >> >>",
                n + 1
            )
            .into(),
        ));
        objects.push((n as u32 + 1, pdf::stream("", content.as_bytes())));
    }
    objects.extend(extra.iter().map(|(n, s)| (*n, s.clone().into_bytes())));
    let refs: Vec<(u32, &[u8])> = objects.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    Document::from_bytes(pdf::build_pdf(&refs, "/Root 1 0 R").0).unwrap()
}

/// Shows `s` at `(x, y)` in user space.
pub fn t(size: u32, x: u32, y: u32, s: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({s}) Tj ET ")
}

/// As [`t`], in bold.
pub fn tb(size: u32, x: u32, y: u32, s: &str) -> String {
    t(size, x, y, s).replace("/F1", "/F2")
}

/// As [`t`], in italics.
pub fn ti(size: u32, x: u32, y: u32, s: &str) -> String {
    t(size, x, y, s).replace("/F1", "/F3")
}

/// Runs of text set one after the other from `(x, y)`: size, bold and text.
pub fn runs(x: u32, y: u32, runs: &[(u32, bool, &str)]) -> String {
    let show = |(size, bold, s): &(u32, bool, &str)| {
        format!("/F{} {size} Tf ({s}) Tj ", 1 + u32::from(*bold))
    };
    let shown: String = runs.iter().map(show).collect();
    format!("BT {x} {y} Td {shown}ET ")
}

pub fn export(doc: &Document, page: usize) -> PageExport {
    pawdf_export::page(&doc.page(page).unwrap(), &Options::default()).unwrap()
}

pub fn p(text: &str) -> Node {
    Node::Paragraph { text: text.into() }
}

pub fn h(level: u8, text: &str) -> Node {
    Node::Heading {
        level,
        text: text.into(),
    }
}

pub fn cell(row: usize, col: usize, text: &str) -> Cell {
    Cell {
        row,
        col,
        row_span: 1,
        col_span: 1,
        header: false,
        text: text.into(),
    }
}

pub fn table(rows: usize, cols: usize, cells: Vec<Cell>) -> Node {
    Node::Table(Table { rows, cols, cells })
}

/// A structure tree under construction.
pub enum K {
    /// An element: its role, further dictionary entries, and its kids.
    El(&'static str, &'static str, Vec<K>),
    /// Marked content: its page and MCID.
    Mc(usize, u32),
}

/// A tagged document with these pages and structure tree.
pub fn tagged(pages: &[&str], roots: Vec<K>) -> Document {
    let mut objects = vec![(100, String::new())];
    let kids = kids(roots, 100, &mut objects);
    objects[0].1 = format!("<< /Type /StructTreeRoot /K [{kids}] >>");
    doc(
        pages,
        "/StructTreeRoot 100 0 R /MarkInfo << /Marked true >>",
        &objects,
    )
}

fn kids(kids: Vec<K>, parent: u32, objects: &mut Vec<(u32, String)>) -> String {
    let mut out = String::new();
    for k in kids {
        out += &match k {
            K::Mc(page, mcid) => {
                format!("<< /Type /MCR /Pg {} 0 R /MCID {mcid} >> ", page_num(page))
            }
            K::El(role, extra, inner) => {
                let num = 100 + objects.len() as u32;
                objects.push((num, String::new()));
                let inner = self::kids(inner, num, objects);
                objects[num as usize - 100].1 =
                    format!("<< /S /{role} /P {parent} 0 R {extra} /K [{inner}] >>");
                format!("{num} 0 R ")
            }
        };
    }
    out
}

/// `body` as a marked-content sequence.
pub fn m(mcid: u32, body: &str) -> String {
    format!("/Span << /MCID {mcid} >> BDC {body}EMC ")
}
