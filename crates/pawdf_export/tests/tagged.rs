mod common;

use common::K::{El, Mc};
use common::{K, export, h, m, p, t, tagged, tb};
use pawdf_export::{Node, html, markdown};
use pawdf_reader::Rect;

fn el(role: &'static str, kids: Vec<K>) -> K {
    El(role, "", kids)
}

/// The HTML of page 0 of a one-page document.
fn page(content: &[String], roots: Vec<K>) -> String {
    html(&export(&tagged(&[&content.concat()], roots), 0).nodes)
}

/// Line `mcid` of a page read top to bottom.
fn line(mcid: u32, text: &str) -> String {
    m(mcid, &t(10, 50, 700 - 30 * mcid, text))
}

#[test]
fn headings_paragraphs_and_lists_in_tree_order() {
    let c = [
        m(1, &t(10, 50, 600, "Body")),
        m(0, &t(10, 50, 700, "Title")),
        m(2, &t(10, 50, 560, "1.")),
        m(3, &t(10, 70, 560, "one")),
        m(4, &t(10, 90, 540, "\\225")),
        m(5, &t(10, 110, 540, "inner")),
    ]
    .concat();
    let li = |label, body| el("LI", vec![el("Lbl", vec![Mc(0, label)]), el("LBody", body)]);
    let inner = el("L", vec![li(4, vec![el("P", vec![Mc(0, 5)])])]);
    let root = vec![
        el("H1", vec![Mc(0, 0)]),
        el("P", vec![Mc(0, 1)]),
        el("L", vec![li(2, vec![Mc(0, 3), inner])]),
    ];
    let out = export(&tagged(&[&c], vec![el("Document", root)]), 0);
    assert_eq!(
        html(&out.nodes),
        "<h1>Title</h1>\n<p>Body</p>\n<ol><li>one<ul><li>inner</li></ul></li></ol>"
    );
    assert_eq!(
        markdown(&out.nodes),
        "# Title\n\nBody\n\n1. one\n   - inner"
    );
}

#[test]
fn h_level_is_sect_depth() {
    let sect = el("Sect", vec![el("Sect", vec![el("H", vec![Mc(0, 1)])])]);
    let c = [line(0, "Top"), line(1, "Deep"), line(2, "Seven")];
    let roots = vec![el("Title", vec![Mc(0, 0)]), sect, el("H7", vec![Mc(0, 2)])];
    assert_eq!(
        page(&c, roots),
        "<h1>Top</h1>\n<h2>Deep</h2>\n<h6>Seven</h6>"
    );
}

#[test]
fn inline_elements_stay_in_their_paragraph() {
    let c = "BT /F1 10 Tf 50 700 Td /Span <</MCID 0>> BDC (see ) Tj EMC \
             /Span <</MCID 1>> BDC (this ) Tj EMC /Span <</MCID 2>> BDC (link) Tj EMC ET ";
    let kids = vec![
        Mc(0, 0),
        el("Span", vec![Mc(0, 1)]),
        el("Link", vec![Mc(0, 2)]),
    ];
    assert_eq!(
        page(&[c.into()], vec![el("P", kids)]),
        "<p>see this link</p>"
    );
}

#[test]
fn term_label_is_kept() {
    let c = [
        m(0, &t(10, 50, 700, "Article 5")),
        m(1, &t(10, 120, 700, "text")),
    ];
    let item = el(
        "LI",
        vec![el("Lbl", vec![Mc(0, 0)]), el("LBody", vec![Mc(0, 1)])],
    );
    let want = "<ul><li>Article 5 text</li></ul>";
    assert_eq!(page(&c, vec![el("L", vec![item])]), want);
}

#[test]
fn table_with_spans_and_caption() {
    let c = [
        m(0, &t(10, 50, 700, "cap")),
        m(1, &t(10, 50, 680, "h")),
        m(2, &t(10, 50, 660, "a")),
        m(3, &t(10, 150, 660, "X")),
    ];
    let head = El("TH", "/A << /O /Table /ColSpan 2 >>", vec![Mc(0, 1)]);
    let replaced = El("Span", "/ActualText (b)", vec![Mc(0, 3)]);
    let row = el(
        "TR",
        vec![el("TD", vec![Mc(0, 2)]), el("TD", vec![replaced])],
    );
    let kids = vec![el("Caption", vec![Mc(0, 0)]), el("TR", vec![head]), row];
    assert_eq!(
        page(&c, vec![el("Table", kids)]),
        "<p>cap</p>\n<table><tr><th colspan=\"2\">h</th></tr><tr><td>a</td><td>b</td></tr></table>"
    );
}

#[test]
fn table_second_page_starts_at_row_zero() {
    let (first, second) = (line(0, "one"), [line(0, "two"), line(1, "three")].concat());
    let row = |page, mcid| el("TR", vec![el("TD", vec![Mc(page, mcid)])]);
    let d = tagged(
        &[&first, &second],
        vec![el("Table", vec![row(0, 0), row(1, 0), row(1, 1)])],
    );
    let [Node::Table(t)] = &export(&d, 1).nodes[..] else {
        panic!("no table");
    };
    let cells: Vec<_> = t.cells.iter().map(|c| (c.row, &c.text[..])).collect();
    assert_eq!((t.rows, cells), (2, vec![(0, "two"), (1, "three")]));
}

#[test]
fn artifacts_are_dropped_and_not_listed() {
    let header = format!("/Artifact BMC {}EMC ", t(10, 50, 770, "Header"));
    let c = [header, line(0, "Body"), line(1, "Footer")].concat();
    let roots = vec![el("P", vec![Mc(0, 0)]), el("Artifact", vec![Mc(0, 1)])];
    let out = export(&tagged(&[&c], roots), 0);
    assert_eq!((out.nodes, out.removed), (vec![p("Body")], vec![]));
}

#[test]
fn unreached_text_is_kept_in_place() {
    let c = [line(0, "one"), t(10, 50, 685, "loose"), line(1, "two")];
    let roots = vec![el("P", vec![Mc(0, 0)]), el("P", vec![Mc(0, 1)])];
    assert_eq!(page(&c, roots), "<p>one</p>\n<p>loose</p>\n<p>two</p>");
}

#[test]
fn unreached_bold_line_is_not_split_off() {
    let c = [
        line(0, "one"),
        tb(10, 50, 500, "Bold line"),
        t(10, 50, 488, "and plain text"),
    ];
    let roots = vec![el("P", vec![Mc(0, 0)])];
    assert_eq!(
        page(&c, roots),
        "<p>one</p>\n<p>Bold line and plain text</p>"
    );
}

#[test]
fn unreached_numbered_lines_are_not_split() {
    let c = [
        line(0, "one"),
        t(18, 50, 500, "1 Alpha"),
        t(18, 50, 480, "2 Beta"),
        t(10, 50, 300, "a longer line of plain body text"),
    ];
    let out = page(&c, vec![el("P", vec![Mc(0, 0)])]);
    assert!(out.contains("<p>1 Alpha 2 Beta</p>"), "{out}");
}

#[test]
fn figure_keeps_alt_and_caption() {
    let picture = format!(
        "q 200 0 0 100 50 500 cm /Im1 Do Q {}",
        t(10, 60, 510, "axis")
    );
    let c = [m(0, &picture), m(1, &t(10, 50, 480, "caption"))];
    let kids = vec![Mc(0, 0), el("Caption", vec![Mc(0, 1)])];
    assert_eq!(
        page(&c, vec![El("Figure", "/Alt (A cat)", kids)]),
        "<img data-index=\"0\" data-bbox=\"50.00 200.00 250.00 300.00\" alt=\"A cat\">\n<p>caption</p>"
    );
}

#[test]
fn figure_in_a_sentence_does_not_split_it() {
    let icon = m(1, "q 20 0 0 20 100 700 cm /Im1 Do Q ");
    let c = [
        m(0, &t(10, 50, 700, "before")),
        icon,
        m(2, &t(10, 85, 700, "after")),
    ];
    let kids = vec![Mc(0, 0), el("Figure", vec![Mc(0, 1)]), Mc(0, 2)];
    let out = page(&c, vec![el("P", kids)]);
    assert!(
        out.starts_with("<p>before after</p>\n<img data-index=\"0\""),
        "{out}"
    );
}

#[test]
fn vector_figure_has_a_box_and_no_index() {
    let c = m(0, "100 100 50 50 re f ");
    let d = tagged(
        &[&c],
        vec![El("Figure", "/ActualText (E=mc)", vec![Mc(0, 0)])],
    );
    let image = Node::Image {
        index: None,
        bbox: Rect {
            x0: 100.,
            y0: 650.,
            x1: 150.,
            y1: 700.,
        },
        alt: Some("E=mc".into()),
    };
    assert_eq!(export(&d, 0).nodes, [image]);
}

#[test]
fn element_actual_text() {
    let c = "BT /F1 10 Tf 50 700 Td /Span <</MCID 0>> BDC (ef) Tj EMC \
             /Span <</MCID 1>> BDC (X) Tj EMC /Span <</MCID 2>> BDC (cient) Tj EMC ET ";
    let ligature = El("Span", "/ActualText (fi)", vec![Mc(0, 1)]);
    let word = el("P", vec![Mc(0, 0), ligature, Mc(0, 2)]);
    assert_eq!(page(&[c.into()], vec![word]), "<p>efficient</p>");

    let logo = [m(0, "100 100 50 50 re f ")];
    let title = El("H1", "/ActualText (Logo)", vec![Mc(0, 0)]);
    assert_eq!(page(&logo, vec![title]), "<h1>Logo</h1>");

    let (first, second) = (line(0, "ha"), line(0, "lf"));
    let whole = El("P", "/ActualText (whole)", vec![Mc(0, 0), Mc(1, 0)]);
    let d = tagged(&[&first, &second], vec![whole]);
    assert_eq!(export(&d, 0).nodes, [p("whole")]);
    assert_eq!(export(&d, 1).nodes, []);
}

#[test]
fn text_appears_once() {
    let twice = vec![el("P", vec![Mc(0, 0)]), el("P", vec![Mc(0, 0)])];
    assert_eq!(page(&[line(0, "one")], twice), "<p>one</p>");

    let nested = [m(0, &[t(10, 50, 700, "outer"), line(1, "inner")].concat())];
    let both = vec![el("P", vec![Mc(0, 0)]), el("P", vec![Mc(0, 1)])];
    assert_eq!(page(&nested, both), "<p>outer</p>\n<p>inner</p>");
    let outer = vec![el("P", vec![Mc(0, 0)])];
    assert_eq!(page(&nested, outer), "<p>outer inner</p>");
}

#[test]
fn page_without_reached_content_takes_the_untagged_path() {
    let second = [
        t(24, 50, 740, "Big Title"),
        t(10, 50, 650, "a longer line of body"),
    ]
    .concat();
    let d = tagged(&[&line(0, "one"), &second], vec![el("P", vec![Mc(0, 0)])]);
    let want = [h(1, "Big Title"), p("a longer line of body")];
    assert_eq!(export(&d, 1).nodes, want);
}

#[test]
fn bullet_in_an_unlabelled_item_is_dropped() {
    let c = [line(0, "- one"), line(1, "a\\) two"), line(2, "-3 degrees")];
    let li = |mcid| el("LI", vec![el("LBody", vec![Mc(0, mcid)])]);
    let want = "<ul><li>one</li><li>a) two</li><li>-3 degrees</li></ul>";
    assert_eq!(page(&c, vec![el("L", vec![li(0), li(1), li(2)])]), want);
}

#[test]
fn turned_text_in_an_element_is_read_upright() {
    let c = [m(0, "BT /F1 1 Tf 0 20 -20 0 30 300 Tm (side text) Tj ET ")];
    assert_eq!(page(&c, vec![el("P", vec![Mc(0, 0)])]), "<p>side text</p>");
}

#[test]
fn numbered_list_stays_numbered_on_its_next_page() {
    let page = |label: &str, text| [line(0, label), line(1, text)].concat();
    let (first, second) = (page("1.", "one"), page("2.", "two"));
    let li = |i| {
        let kid = |role, mcid| el(role, vec![Mc(i, mcid)]);
        el("LI", vec![kid("Lbl", 0), kid("LBody", 1)])
    };
    let doc = common::tagged(&[&first, &second], vec![el("L", vec![li(0), li(1)])]);
    let second = html(&common::export(&doc, 1).nodes);
    assert_eq!(second, "<ol start=\"2\"><li>two</li></ol>");
}

/// A list with these labels, whose items read `x`.
fn labelled(labels: &[&str]) -> String {
    let mut content = Vec::new();
    let mut items = Vec::new();
    for (i, label) in (0..).zip(labels) {
        content.push(m(2 * i, &t(10, 50, 700 - 20 * i, label)));
        content.push(m(2 * i + 1, &t(10, 120, 700 - 20 * i, "x")));
        let kids = [("Lbl", 2 * i), ("LBody", 2 * i + 1)];
        items.push(el(
            "LI",
            kids.map(|(role, mcid)| el(role, vec![Mc(0, mcid)])).into(),
        ));
    }
    page(&content, vec![el("L", items)])
}

#[test]
fn label_is_dropped_only_when_the_list_shows_it() {
    for (labels, want) in [
        (vec!["1.", "2."], "<ol><li>x</li><li>x</li></ol>"),
        (
            vec!["5.", "6."],
            "<ol start=\"5\"><li>x</li><li>x</li></ol>",
        ),
        (vec!["\\225", "\\225"], "<ul><li>x</li><li>x</li></ul>"),
        (
            vec!["CLI", "CV", "CI"],
            "<ul><li>CLI x</li><li>CV x</li><li>CI x</li></ul>",
        ),
        (vec!["V", "m"], "<ul><li>V x</li><li>m x</li></ul>"),
        (vec!["200", "404"], "<ul><li>200 x</li><li>404 x</li></ul>"),
        (vec!["2.1", "2.2"], "<ul><li>2.1 x</li><li>2.2 x</li></ul>"),
    ] {
        assert_eq!(labelled(&labels), want, "{labels:?}");
    }
}

#[test]
fn item_actual_text_is_not_taken_for_a_label() {
    let item = El("LI", "/ActualText (CV)", vec![el("Lbl", vec![Mc(0, 0)])]);
    let out = page(&[line(0, "x")], vec![el("L", vec![item])]);
    assert_eq!(out, "<ul><li>CV</li></ul>");
}

#[test]
fn cell_text_appears_once() {
    let row = |cells: Vec<K>| el("Table", vec![el("TR", cells)]);
    let td = |kids| el("TD", kids);
    let shared = row(vec![
        td(vec![Mc(0, 0)]),
        td(vec![Mc(0, 0)]),
        td(vec![Mc(0, 0)]),
    ]);
    assert_eq!(
        page(&[line(0, "one")], vec![shared]),
        "<table><tr><td>one</td><td></td><td></td></tr></table>"
    );

    let c = [line(0, "cap"), line(1, "cell")];
    let captioned = row(vec![td(vec![el("Caption", vec![Mc(0, 0)]), Mc(0, 1)])]);
    let want = "<table><tr><td>cap cell</td></tr></table>";
    assert_eq!(page(&c, vec![captioned]), want);

    let inner = row(vec![td(vec![Mc(0, 1)])]);
    assert_eq!(page(&c, vec![row(vec![td(vec![Mc(0, 0), inner])])]), want);
}

#[test]
fn figure_appears_once() {
    let c = [
        m(0, "q 200 0 0 100 50 500 cm /Im1 Do Q "),
        line(1, "cap"),
        line(2, "cell"),
    ];
    let figure = || el("Figure", vec![Mc(0, 0)]);
    let caption = el("Caption", vec![figure(), Mc(0, 1)]);
    let row = el("TR", vec![el("TD", vec![Mc(0, 2)])]);
    let out = page(&c, vec![el("Table", vec![caption, row])]);
    assert_eq!(out.matches("<img").count(), 1, "{out}");
    let out = page(&c, vec![figure(), figure(), figure()]);
    assert_eq!(out.matches("<img").count(), 1, "{out}");
}

#[test]
fn actual_text_of_shared_content_appears_once() {
    let whole = || El("P", "/ActualText (whole)", vec![Mc(0, 0)]);
    assert_eq!(
        page(&[line(0, "one")], vec![whole(), whole()]),
        "<p>whole</p>"
    );
}

#[test]
fn drawn_cell_keeps_its_actual_text_and_a_list_its_labels() {
    let c = [
        m(0, "100 100 5 5 re f "),
        line(1, "1."),
        line(2, "step"),
        line(3, "3 kg"),
    ];
    let item = el(
        "LI",
        vec![el("Lbl", vec![Mc(0, 1)]), el("LBody", vec![Mc(0, 2)])],
    );
    let cells = vec![
        El("TD", "/ActualText (Yes)", vec![Mc(0, 0)]),
        el("TD", vec![el("L", vec![item])]),
        el("TD", vec![el("P", vec![Mc(0, 3)])]),
    ];
    assert_eq!(
        page(&c, vec![el("Table", vec![el("TR", cells)])]),
        "<table><tr><td>Yes</td><td>1. step</td><td>3 kg</td></tr></table>"
    );
}

#[test]
fn lines_do_not_make_a_table_of_tagged_text() {
    let rows = [
        (690, "a", "b", "c"),
        (670, "d", "e", "f"),
        (655, "g", "h", "i"),
    ];
    let texts = rows.map(|(y, a, b, c)| [(50, a), (150, b), (250, c)].map(|(x, s)| t(10, x, y, s)));
    let lines = [705, 685, 645].map(|y| format!("45 {y} m 345 {y} l S "));
    let marked = [lines.concat(), m(0, &texts.concat().concat())];
    assert_eq!(
        page(&marked, vec![el("P", vec![Mc(0, 0)])]),
        page(&marked[1..], vec![el("P", vec![Mc(0, 0)])])
    );
    let untagged = format!("{}{}", marked[0], texts.concat().concat());
    let out = html(&export(&common::doc(&[&untagged], "", &[]), 0).nodes);
    assert!(out.starts_with("<table>"), "{out}");
}
