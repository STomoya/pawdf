mod common;

use common::{h, p, t};
use pawdf_export::{Error, Node, Options, PageExport, html, markdown};
use pawdf_reader::DiagnosticKind;

fn export(content: &str) -> PageExport {
    common::export(&common::doc(&[content], "", &[]), 0)
}

fn headings(e: &PageExport) -> Vec<&Node> {
    let heading = |n: &&Node| matches!(n, Node::Heading { .. });
    e.nodes.iter().filter(heading).collect()
}

/// Lines of 10 pt text from `(x, y)` down.
fn body(x: u32, y: u32, lines: u32) -> String {
    let line = |i| t(10, x, y - 12 * i, "plain body text that goes on");
    (0..lines).map(line).collect()
}

#[test]
fn headings_by_size() {
    let c = [
        t(24, 50, 740, "Big Title"),
        t(18, 50, 690, "Section"),
        t(10, 50, 650, "Body text one"),
        t(10, 50, 638, "contin-"),
        t(10, 50, 626, "ues here with more words."),
    ]
    .concat();
    let out = export(&c);
    let text = "Body text one continues here with more words.";
    assert_eq!(out.nodes, [h(1, "Big Title"), h(2, "Section"), p(text)]);
    assert_eq!(
        html(&out.nodes),
        format!("<h1>Big Title</h1>\n<h2>Section</h2>\n<p>{text}</p>")
    );
    assert_eq!(
        markdown(&out.nodes),
        format!("# Big Title\n\n## Section\n\n{text}")
    );
}

#[test]
fn drop_cap_is_not_a_heading() {
    let out = export(&[t(40, 50, 680, "T"), body(90, 700, 3)].concat());
    assert!(headings(&out).is_empty(), "{out:?}");
    assert!(html(&out.nodes).contains('T'));
}

#[test]
fn four_large_lines_are_a_paragraph() {
    let large: String = (0..4).map(|i| t(18, 50, 700 - 20 * i, "large")).collect();
    let out = export(&[large, body(50, 500, 6)].concat());
    assert_eq!(out.nodes[0], p("large large large large"));
    assert!(headings(&out).is_empty());
}

#[test]
fn scaled_text_uses_its_real_size() {
    let title = "BT /F1 1 Tf 24 0 0 24 50 740 Tm (Big Title) Tj ET ";
    let out = export(&[title, &body(50, 650, 3)].concat());
    assert_eq!(out.nodes[0], h(1, "Big Title"));
}

#[test]
fn span_actual_text_replaces_glyphs() {
    let show = |s: &str| {
        format!(
            "BT /F1 10 Tf 50 700 Td (an ) Tj /Span << /ActualText ({s}) >> BDC (XYZ) Tj EMC ( day) Tj ET"
        )
    };
    assert_eq!(export(&show("office")).nodes, [p("an office day")]);
    assert_eq!(export(&show("")).nodes, [p("an day")]);
}

#[test]
fn blank_page_is_empty() {
    let out = export("");
    assert_eq!((out.nodes.len(), out.diagnostics.len()), (0, 0));
    assert_eq!((html(&out.nodes), markdown(&out.nodes)), Default::default());
}

#[test]
fn reading_diagnostics_pass_through() {
    let out = export("Q");
    assert_eq!(out.diagnostics[0].kind, DiagnosticKind::UnbalancedRestore);
}

#[test]
fn bad_params_are_an_error() {
    let mut options = Options::default();
    options.params.char_margin = f64::NAN;
    let doc = common::doc(&[""], "", &[]);
    let out = pawdf_export::page(&doc.page(0).unwrap(), &options);
    assert!(matches!(out, Err(Error::Layout(_))));
}
