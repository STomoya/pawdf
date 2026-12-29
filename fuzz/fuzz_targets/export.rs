#![no_main]

#[path = "common.rs"]
mod common;

use libfuzzer_sys::fuzz_target;
use pawdf_export::{Options, document, html, html_start, markdown, markdown_start};
use pawdf_reader::Document;

const CONTENT: &[u8] = b"/P <</MCID 0>> BDC BT /F1 24 Tf 50 740 Td (1. Title) Tj ET EMC \
/P <</MCID 1>> BDC BT /F1 10 Tf 50 700 Td (some text-) Tj 0 -12 Td (more) Tj ET \
/Span <</MCID 2>> BDC BT /F1 1 Tf 0 10 -10 0 90 600 Tm (turned) Tj ET EMC EMC \
/Figure <</MCID 3>> BDC 50 400 200 100 re S BT /F1 8 Tf 60 420 Td (label) Tj ET EMC \
BT /F1 10 Tf 50 20 Td (Page 1) Tj ET";

// Input: an even first byte, then a whole PDF; or an odd one, then objects 5.., split at 0xFF,
// where object 5 is `/StructTreeRoot`.
fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = data.split_first() else {
        return;
    };
    let pdf = match mode % 2 {
        0 => data.to_vec(),
        _ => common::objects(
            "/StructTreeRoot 5 0 R",
            "/StructParents 0 /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>",
            CONTENT,
            data,
        ),
    };
    if let Ok(doc) = Document::from_bytes(pdf)
        && let Ok(pages) = document(&doc, &Options::default())
    {
        for page in pages {
            let _ = (html(&page.nodes), markdown(&page.nodes));
            let _ = (html_start(&page.continues), markdown_start(&page.continues));
        }
    }
});
