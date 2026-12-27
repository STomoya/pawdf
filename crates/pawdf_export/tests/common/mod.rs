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

/// A document of 600 × 800 pages with these contents. Resources: Helvetica `/F1`, a 64 × 64
/// image `/Im1` and an 8 × 8 one `/Im2`. `catalog` is added to the catalog; `extra` holds
/// objects from 100.
pub fn doc(pages: &[&str], catalog: &str, extra: &[(u32, String)]) -> Document {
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
            format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into(),
        ),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
        (4, image(64)),
        (5, image(8)),
    ];
    for (i, content) in pages.iter().enumerate() {
        let n = page_num(i);
        objects.push((
            n as u32,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {} 0 R /Resources \
                 << /Font << /F1 3 0 R >> /XObject << /Im1 4 0 R /Im2 5 0 R >> >> >>",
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
