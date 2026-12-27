mod common;

use common::K::{El, Mc};
use common::{h, m, p, t};
use pawdf_export::{Options, PageExport};
use pawdf_reader::{DiagnosticKind, Document};

fn export(doc: &Document) -> Vec<PageExport> {
    pawdf_export::document(doc, &Options::default()).unwrap()
}

fn pages(contents: &[String]) -> Document {
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    common::doc(&contents, "", &[])
}

/// A page with a header, a body line and a footer.
fn page(header: &str, body: &str, footer: &str) -> String {
    [
        t(10, 50, 770, header),
        t(10, 50, 400, body),
        t(10, 50, 20, footer),
    ]
    .concat()
}

const BODIES: [&str; 4] = ["alpha", "beta", "gamma", "delta"];

fn report() -> Document {
    let page = |(i, b): (usize, &&str)| page("Annual Report", b, &format!("Report {}", i + 1));
    pages(&BODIES.iter().enumerate().map(page).collect::<Vec<_>>())
}

#[test]
fn running_header_and_numbers_are_removed() {
    let out = export(&report());
    assert_eq!(out.len(), 4);
    for (i, page) in out.iter().enumerate() {
        assert_eq!(page.nodes, [p(BODIES[i])]);
        let footer = format!("Report {}", i + 1);
        assert_eq!(page.removed, ["Annual Report".to_owned(), footer]);
    }
}

#[test]
fn alternating_headers_are_removed() {
    let side = |i: usize| ["Left", "Right"][i % 2];
    let contents: Vec<_> = (0..7)
        .map(|i| [t(10, 50, 770, side(i)), t(10, 50, 400, "body")].concat())
        .collect();
    for page in export(&pages(&contents)) {
        assert_eq!(page.nodes, [p("body")]);
    }
}

#[test]
fn two_pages_drop_only_page_numbers() {
    let out = export(&pages(&[
        page("Head", "alpha", "1"),
        page("Head", "beta", "2"),
    ]));
    assert_eq!(out[0].nodes, [p("Head"), p("alpha")]);
    assert_eq!(out[1].nodes, [p("Head"), p("beta")]);
    assert_eq!(
        (&out[0].removed[..], &out[1].removed[..]),
        (&["1".into()][..], &["2".into()][..])
    );
}

#[test]
fn repeated_body_text_is_kept() {
    let contents = vec![t(10, 50, 400, "same"); 5];
    for page in export(&pages(&contents)) {
        assert_eq!((page.nodes, page.removed), (vec![p("same")], vec![]));
    }
}

#[test]
fn one_page_functions_remove_nothing() {
    let out = common::export(&report(), 0);
    assert_eq!(out.nodes, [p("Annual Report"), p("alpha"), p("Report 1")]);
    assert!(out.removed.is_empty());
}

#[test]
fn heading_levels_are_shared_across_pages() {
    let with_body = |size, title| {
        [
            t(size, 50, 600, title),
            t(10, 50, 400, "a line of plain body text"),
        ]
        .concat()
    };
    let doc = pages(&[with_body(24, "Big"), with_body(18, "Small")]);
    let out = export(&doc);
    assert_eq!(out[0].nodes[0], h(1, "Big"));
    assert_eq!(out[1].nodes[0], h(2, "Small"));
    assert_eq!(common::export(&doc, 1).nodes[0], h(1, "Small"));
}

#[test]
fn tagged_pages_are_left_alone() {
    let content = m(0, &t(10, 50, 770, "Top line"));
    let kids = (0..4).map(|i| El("P", "", vec![Mc(i, 0)])).collect();
    for page in export(&common::tagged(&[content.as_str(); 4], kids)) {
        assert_eq!(page.nodes, [p("Top line")]);
    }
}

#[test]
fn tree_diagnostics_are_reported_once() {
    let content = m(0, &t(10, 50, 400, "text"));
    let kids = (0..2)
        .map(|i| El("P", "/ID 5 /A 7", vec![Mc(i, 0)]))
        .collect();
    let bad = |e: &PageExport| {
        let kind = |d: &&pawdf_reader::Diagnostic| d.kind == DiagnosticKind::BadStructTree;
        e.diagnostics.iter().filter(kind).count()
    };
    let doc = common::tagged(&[content.as_str(); 2], kids);
    let counts: Vec<_> = export(&doc).iter().map(bad).collect();
    assert!(counts[0] > 0);
    assert_eq!(counts[1], 0);
    assert_eq!(bad(&common::export(&doc, 1)), counts[0]);
}

#[test]
fn large_title_is_not_a_page_number() {
    for title in ["2024", "xi", "7"] {
        let c = [
            t(24, 50, 750, title),
            t(10, 50, 400, "some body text"),
            t(10, 50, 20, "1"),
        ];
        let out = export(&pages(&[c.concat()]));
        let title = format!("{title}\"");
        assert!(format!("{:?}", out[0].nodes[0]).contains(&title), "{out:?}");
        assert_eq!(out[0].removed, ["1"]);
    }
}

#[test]
fn bad_params_are_an_error_without_pages() {
    let mut options = Options::default();
    options.params.boxes_flow = Some(2.);
    let out = pawdf_export::document(&pages(&[]), &options);
    assert!(
        matches!(out, Err(pawdf_export::Error::Layout(_))),
        "{out:?}"
    );
}

#[test]
fn text_without_a_size_is_no_heading() {
    let line = |y: u32, s: &str| format!("BT /F1 0.1 Tf 50 {y} Td ({s}) Tj ET ");
    let c = [line(400, "tiny text"), line(20, "12")].concat();
    let out = export(&pages(&[c]));
    assert_eq!(out[0].nodes, [p("tiny text")]);
    assert_eq!(out[0].removed, ["12"]);
}
