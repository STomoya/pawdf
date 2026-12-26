#![cfg(feature = "serde")]

use pawdf_layout::Layout;
use pawdf_layout::pdfminer::{Params, analyze};
use pawdf_layout::table::{RuledParams, Tables, ruled};
use pawdf_reader::{Document, PageContent, Rect, Rotation};

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
    postcard::from_bytes(&postcard::to_allocvec(value).unwrap()).unwrap()
}

/// A 2×2 ruled grid with one word per cell, on a 300 × 300 page.
fn grid_page() -> (Document, PageContent) {
    let content = b"0 0 0 RG 1 w 50 150 200 100 re S 150 150 m 150 250 l S 50 200 m 250 200 l S \
        BT /F1 10 Tf 60 230 Td (aa) Tj 100 0 Td (bb) Tj -100 -50 Td (cc) Tj 100 0 Td (dd) Tj ET";
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let stream = format!("<< /Length {} >>\nstream\n", content.len());
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        [stream.as_bytes(), content, b"\nendstream"].concat(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    let doc = Document::from_bytes(pdf).unwrap();
    let content = doc.page(0).unwrap().content();
    (doc, content)
}

const MEDIA: Rect = Rect {
    x0: 0.,
    y0: 0.,
    x1: 300.,
    y1: 300.,
};

#[test]
fn layout_round_trips() {
    let (_, content) = grid_page();
    let layout = analyze(&content, MEDIA, Rotation::R0, &Params::default()).unwrap();
    assert!(!layout.blocks.is_empty());
    assert_eq!(round_trip::<Layout>(&layout), layout);
}

#[test]
fn tables_round_trip() {
    let (doc, content) = grid_page();
    let display = doc.page(0).unwrap().display_matrix();
    let tables = ruled(
        &content,
        MEDIA,
        Rotation::R0,
        &display,
        None,
        &RuledParams::default(),
        &Params::default(),
    )
    .unwrap();
    assert_eq!(tables.tables.len(), 1);
    assert_eq!(round_trip::<Tables>(&tables), tables);
}
