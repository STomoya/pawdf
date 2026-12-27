use std::sync::Arc;

use pawdf_layout::Error;
use pawdf_layout::pdfminer::Params;
use pawdf_layout::table::{Table, tagged};
use pawdf_reader::{
    Color, Glyph, MarkedContent, MarkedContentRef, Matrix, ObjectRef, PageContent, Point, Rect,
    Ref, RenderMode, Rotation, StructElement, StructKid, StructTree, WritingMode,
};

const MEDIA: Rect = Rect {
    x0: 0.,
    y0: 0.,
    x1: 300.,
    y1: 300.,
};

const DISPLAY: Matrix = Matrix {
    a: 1.,
    b: 0.,
    c: 0.,
    d: -1.,
    e: 0.,
    f: 300.,
};

/// A glyph with its top-left corner at `(x, y)` in display space, 10 points square.
fn glyph(text: &str, x: f64, y: f64) -> Glyph {
    let (x0, y0, x1, y1) = (x, 290. - y, x + 10., 300. - y);
    Glyph {
        text: text.into(),
        code: 0,
        font: 0,
        size: 10.,
        matrix: Matrix::IDENTITY,
        origin: Point { x: x0, y: y0 },
        advance: 10.,
        bbox: Rect { x0, y0, x1, y1 },
        wmode: WritingMode::Horizontal,
        render_mode: RenderMode::Fill,
        fill: Color::Gray(0.),
        stroke: Color::Gray(0.),
        fill_alpha: 1.,
        stroke_alpha: 1.,
        clip: None,
        hidden: false,
    }
}

fn marked(stream: Option<Ref>, mcid: u32, glyph: usize) -> MarkedContent {
    MarkedContent {
        tag: "Span".into(),
        mcid: Some(mcid),
        stream,
        actual_text: None,
        artifact_type: None,
        artifact_subtype: None,
        glyphs: glyph..glyph + 1,
        paths: 0..0,
        images: 0..0,
    }
}

/// Glyph `i` is marked with MCID `i`.
fn content(glyphs: Vec<Glyph>) -> PageContent {
    PageContent {
        marked_contents: (0..glyphs.len())
            .map(|i| marked(None, i as u32, i))
            .collect(),
        glyphs,
        paths: vec![],
        images: vec![],
        fonts: vec![],
        diagnostics: vec![],
    }
}

fn el(role: &str, children: Vec<StructKid>) -> StructKid {
    StructKid::Element(Arc::new(StructElement {
        role: role.into(),
        standard: role.into(),
        title: None,
        alt: None,
        actual_text: None,
        lang: None,
        expansion: None,
        page: None,
        row_span: 1,
        col_span: 1,
        children,
    }))
}

fn span(kid: StructKid, rows: u32, cols: u32) -> StructKid {
    match kid {
        StructKid::Element(e) => StructKid::Element(Arc::new(StructElement {
            row_span: rows,
            col_span: cols,
            ..Arc::unwrap_or_clone(e)
        })),
        k => k,
    }
}

fn mc_on(page: usize, mcid: u32) -> StructKid {
    StructKid::MarkedContent(MarkedContentRef {
        page: Some(page),
        mcid,
        stream: None,
    })
}

fn td(mcid: u32) -> StructKid {
    el("TD", vec![mc_on(0, mcid)])
}

fn th(mcid: u32) -> StructKid {
    el("TH", vec![mc_on(0, mcid)])
}

fn tree(roots: Vec<StructKid>) -> StructTree {
    StructTree {
        roots: roots
            .into_iter()
            .filter_map(|k| match k {
                StructKid::Element(e) => Some(e),
                _ => None,
            })
            .collect(),
        diagnostics: vec![],
    }
}

fn run(content: &PageContent, roots: Vec<StructKid>, region: Option<Rect>) -> Vec<Table> {
    tagged(
        content,
        &tree(roots),
        0,
        MEDIA,
        Rotation::R0,
        &DISPLAY,
        region,
        &Params::default(),
    )
    .unwrap()
    .tables
}

/// `(row, col, row_span, col_span, header, text)` per cell.
fn grid(t: &Table) -> Vec<(usize, usize, usize, usize, bool, String)> {
    t.cells
        .iter()
        .map(|c| {
            let text = c
                .layout
                .blocks
                .iter()
                .map(|b| b.text.trim())
                .collect::<Vec<_>>()
                .join("|");
            (c.row, c.col, c.row_span, c.col_span, c.header, text)
        })
        .collect()
}

fn s(t: &str) -> String {
    t.into()
}

fn abcd() -> PageContent {
    content(vec![
        glyph("a", 10., 10.),
        glyph("b", 50., 10.),
        glyph("c", 10., 30.),
        glyph("d", 50., 30.),
    ])
}

#[test]
fn simple_table() {
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![el("TR", vec![th(0), th(1)]), el("TR", vec![td(2), td(3)])],
        )],
        None,
    );
    assert_eq!(got.len(), 1);
    let t = &got[0];
    assert_eq!((t.rows, t.cols), (2, 2));
    assert_eq!(
        grid(t),
        [
            (0, 0, 1, 1, true, s("a")),
            (0, 1, 1, 1, true, s("b")),
            (1, 0, 1, 1, false, s("c")),
            (1, 1, 1, 1, false, s("d")),
        ]
    );
    assert_eq!(
        t.cells[0].bbox,
        Some(Rect {
            x0: 10.,
            y0: 10.,
            x1: 20.,
            y1: 20.
        })
    );
    assert_eq!(
        t.bbox,
        Rect {
            x0: 10.,
            y0: 10.,
            x1: 60.,
            y1: 40.
        }
    );
}

#[test]
fn sections_and_nested_content() {
    let got = run(
        &abcd(),
        vec![el(
            "Document",
            vec![el(
                "Table",
                vec![
                    el("THead", vec![el("TR", vec![th(0), th(1)])]),
                    el(
                        "TBody",
                        vec![el(
                            "TR",
                            vec![el("TD", vec![el("P", vec![mc_on(0, 2), mc_on(0, 3)])])],
                        )],
                    ),
                ],
            )],
        )],
        None,
    );
    assert_eq!(
        grid(&got[0]),
        [
            (0, 0, 1, 1, true, s("a")),
            (0, 1, 1, 1, true, s("b")),
            (1, 0, 1, 1, false, s("c|d")),
        ]
    );
}

#[test]
fn spans_push_later_cells_right() {
    // a spans two rows, b spans two columns: row 1 is d at column 1, then c at column 2.
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![
                el("TR", vec![span(td(0), 2, 1), span(td(1), 1, 2)]),
                el("TR", vec![td(3), td(2)]),
            ],
        )],
        None,
    );
    let t = &got[0];
    assert_eq!((t.rows, t.cols), (2, 3));
    assert_eq!(
        grid(t),
        [
            (0, 0, 2, 1, false, s("a")),
            (0, 1, 1, 2, false, s("b")),
            (1, 1, 1, 1, false, s("d")),
            (1, 2, 1, 1, false, s("c")),
        ]
    );
}

#[test]
fn huge_spans_are_clipped_to_the_rows() {
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![
                el("TR", vec![span(td(0), u32::MAX, u32::MAX)]),
                el("TR", vec![td(1)]),
            ],
        )],
        None,
    );
    let t = &got[0];
    assert_eq!(t.rows, 2);
    assert_eq!(t.cells[0].row_span, 2);
    assert_eq!(t.cells[1].col, u32::MAX as usize);
}

#[test]
fn nested_table_is_returned_too() {
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![el(
                "TR",
                vec![
                    td(0),
                    el("TD", vec![el("Table", vec![el("TR", vec![td(1)])])]),
                ],
            )],
        )],
        None,
    );
    assert_eq!(got.len(), 2);
    assert_eq!(
        grid(&got[0]),
        [(0, 0, 1, 1, false, s("a")), (0, 1, 1, 1, false, s("b"))]
    );
    assert_eq!(grid(&got[1]), [(0, 0, 1, 1, false, s("b"))]);
}

#[test]
fn rows_on_other_pages_are_dropped() {
    let other = el("TD", vec![mc_on(1, 2)]);
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![el("TR", vec![other.clone()]), el("TR", vec![td(0), other])],
        )],
        None,
    );
    let t = &got[0];
    assert_eq!(t.rows, 2);
    assert_eq!(
        grid(t),
        [(1, 0, 1, 1, false, s("a")), (1, 1, 1, 1, false, s(""))]
    );
    assert_eq!(t.cells[1].bbox, None);
}

#[test]
fn table_without_glyphs_here_is_skipped() {
    let got = run(
        &abcd(),
        vec![
            el("Table", vec![el("TR", vec![el("TD", vec![mc_on(1, 0)])])]),
            el("Table", vec![el("TR", vec![el("TD", vec![mc_on(0, 9)])])]),
            el("Table", vec![td(0), el("TR", vec![])]),
        ],
        None,
    );
    assert!(got.is_empty());
}

#[test]
fn hidden_glyphs_are_left_out() {
    let mut c = abcd();
    c.glyphs[1].hidden = true;
    let got = run(
        &c,
        vec![el(
            "Table",
            vec![el("TR", vec![el("TD", vec![mc_on(0, 0), mc_on(0, 1)])])],
        )],
        None,
    );
    let cell = &got[0].cells[0];
    assert_eq!(grid(&got[0])[0].5, "a");
    assert_eq!(cell.bbox.map(|b| b.x1), Some(20.));
}

#[test]
fn form_xobject_content_is_matched_by_stream() {
    let form = Ref {
        num: 9,
        generation: 0,
    };
    let mut c = abcd();
    c.marked_contents.push(marked(Some(form), 0, 3));
    let in_form = el(
        "TD",
        vec![
            StructKid::Object(ObjectRef {
                object: form,
                page: Some(0),
                annotation: None,
            }),
            StructKid::MarkedContent(MarkedContentRef {
                page: Some(0),
                mcid: 0,
                stream: Some(form),
            }),
        ],
    );
    let got = run(&c, vec![el("Table", vec![el("TR", vec![in_form])])], None);
    assert_eq!(grid(&got[0])[0].5, "d");
}

#[test]
fn region_keeps_overlapping_tables() {
    let roots = || {
        vec![
            el("Table", vec![el("TR", vec![td(0)])]),
            el("Table", vec![el("TR", vec![td(3)])]),
        ]
    };
    // Reversed corners, overlapping only the second table (display box 50..60 × 30..40).
    let r = Rect {
        x0: 70.,
        y0: 45.,
        x1: 55.,
        y1: 35.,
    };
    let got = run(&abcd(), roots(), Some(r));
    assert_eq!(got.len(), 1);
    assert_eq!(grid(&got[0])[0].5, "d");
    // Touching an edge is not overlapping.
    let r = Rect {
        x0: 60.,
        y0: 0.,
        x1: 70.,
        y1: 100.,
    };
    assert!(run(&abcd(), roots(), Some(r)).is_empty());
}

#[test]
fn non_finite_region_is_rejected() {
    let r = Rect {
        x0: f64::NAN,
        y0: 0.,
        x1: 1.,
        y1: 1.,
    };
    // No marked content: the arguments are still checked before the early return.
    let call = |region, params| {
        tagged(
            &content(vec![]),
            &tree(vec![]),
            0,
            MEDIA,
            Rotation::R0,
            &DISPLAY,
            region,
            &params,
        )
    };
    assert_eq!(
        call(Some(r), Params::default()),
        Err(Error::InvalidParam { name: "region" })
    );
    let params = Params {
        line_margin: f64::NAN,
        ..Default::default()
    };
    assert_eq!(
        call(None, params),
        Err(Error::InvalidParam {
            name: "line_margin"
        })
    );
}

#[test]
fn row_with_only_missing_sequences_is_dropped() {
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![
                el("TR", vec![td(0)]),
                el("TR", vec![el("TD", vec![mc_on(0, 9)])]),
            ],
        )],
        None,
    );
    assert_eq!(grid(&got[0]), [(0, 0, 1, 1, false, s("a"))]);
}

#[test]
fn row_span_ends_after_its_rows() {
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![
                el("TR", vec![span(td(0), 2, 1), td(0)]),
                el("TR", vec![td(1)]),
                el("TR", vec![td(2), el("TD", vec![mc_on(0, 3), mc_on(0, 3)])]),
            ],
        )],
        None,
    );
    let g: Vec<_> = grid(&got[0]).into_iter().map(|c| (c.0, c.1, c.5)).collect();
    assert_eq!(
        g,
        [
            (0, 0, s("a")),
            (0, 1, s("")),
            (1, 1, s("b")),
            (2, 0, s("c")),
            (2, 1, s("d")),
        ]
    );
}

#[test]
fn overlapping_spans_push_a_cell_past_both() {
    // Row 2 sees b's span at column 2 opened before c's at columns 1 to 3, which covers it.
    let got = run(
        &abcd(),
        vec![el(
            "Table",
            vec![
                el("TR", vec![span(td(0), 2, 1), td(0), span(td(1), 3, 1)]),
                el("TR", vec![span(td(2), 2, 3)]),
                el("TR", vec![td(3), td(3)]),
            ],
        )],
        None,
    );
    let g: Vec<_> = grid(&got[0]).into_iter().map(|c| (c.0, c.1)).collect();
    assert_eq!(g, [(0, 0), (0, 1), (0, 2), (1, 1), (2, 0), (2, 4)]);
}

#[test]
fn many_open_spans_push_each_cell_past_them_all() {
    let n = 500;
    let rows = (0..n)
        .map(|_| el("TR", vec![span(td(0), u32::MAX, 1)]))
        .collect();
    let got = run(&abcd(), vec![el("Table", rows)], None);
    let cols: Vec<usize> = got[0].cells.iter().map(|c| c.col).collect();
    assert_eq!(cols, (0..n).collect::<Vec<_>>());
}

#[test]
fn stream_generation_is_ignored() {
    let mut c = abcd();
    c.marked_contents.push(marked(
        Some(Ref {
            num: 9,
            generation: 0,
        }),
        0,
        3,
    ));
    let cell = el(
        "TD",
        vec![StructKid::MarkedContent(MarkedContentRef {
            page: Some(0),
            mcid: 0,
            stream: Some(Ref {
                num: 9,
                generation: 1,
            }),
        })],
    );
    let got = run(&c, vec![el("Table", vec![el("TR", vec![cell])])], None);
    assert_eq!(grid(&got[0])[0].5, "d");
}

#[test]
fn table_with_only_hidden_glyphs_is_skipped() {
    let mut c = abcd();
    c.glyphs[0].hidden = true;
    c.marked_contents.push(MarkedContent {
        mcid: None,
        ..marked(None, 0, 1)
    });
    assert!(run(&c, vec![el("Table", vec![el("TR", vec![td(0)])])], None).is_empty());
}

#[test]
fn multi_page_table_gives_each_page_its_rows() {
    let cell = |page, mcid| el("TD", vec![mc_on(page, mcid)]);
    let table = el(
        "Table",
        vec![
            el("THead", vec![el("TR", vec![cell(0, 0), cell(0, 1)])]),
            el(
                "TBody",
                vec![
                    // Off page 1: its span and width still place page 1's cells.
                    el("TR", vec![span(cell(0, 2), 2, 1), cell(0, 3), cell(0, 3)]),
                    el("TR", vec![cell(1, 0)]),
                ],
            ),
            el("TR", vec![cell(1, 1), cell(1, 2)]),
        ],
    );
    let elsewhere = el("Table", vec![el("TR", vec![cell(2, 0)])]);
    let tree = tree(vec![table, elsewhere]);
    let page = |n| {
        tagged(
            &abcd(),
            &tree,
            n,
            MEDIA,
            Rotation::R0,
            &DISPLAY,
            None,
            &Params::default(),
        )
        .unwrap()
        .tables
    };
    let at = |t: &Table| -> Vec<_> { grid(t).into_iter().map(|c| (c.0, c.1, c.5)).collect() };
    let first = page(0);
    let second = page(1);
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_eq!((first[0].rows, first[0].cols), (4, 3));
    assert_eq!((second[0].rows, second[0].cols), (4, 3));
    assert_eq!(
        at(&first[0]),
        [
            (0, 0, s("a")),
            (0, 1, s("b")),
            (1, 0, s("c")),
            (1, 1, s("d")),
            (1, 2, s("")),
        ]
    );
    assert_eq!(
        at(&second[0]),
        [(2, 1, s("a")), (3, 0, s("b")), (3, 1, s("c"))]
    );
}

#[test]
fn table_with_content_only_nested_in_a_later_cell_is_kept() {
    let cell = el("TD", vec![el("P", vec![mc_on(0, 0)])]);
    let row = el("TR", vec![el("TD", vec![]), cell]);
    let got = run(&abcd(), vec![el("Table", vec![row])], None);
    assert_eq!(got.len(), 1);
}

#[test]
fn table_with_content_only_in_its_foot_is_kept() {
    let foot = el("TFoot", vec![el("TR", vec![td(0)])]);
    let got = run(&abcd(), vec![el("Table", vec![foot])], None);
    assert_eq!(grid(&got[0]), [(0, 0, 1, 1, false, s("a"))]);
}

fn texts(t: &Table) -> Vec<String> {
    grid(t).into_iter().map(|c| c.5).collect()
}

#[test]
fn shared_content_is_in_the_first_cell_only() {
    let t = el(
        "Table",
        vec![
            el("TR", vec![td(0), td(0), td(1)]),
            el("TR", vec![td(0), td(1)]),
        ],
    );
    let [t] = &run(&abcd(), vec![t], None)[..] else {
        panic!()
    };
    assert_eq!(texts(t), ["a", "", "b", "", ""]);
    assert_eq!((t.rows, t.cells[3].row, t.cells[3].bbox), (2, 1, None));
}

#[test]
fn shared_content_is_in_the_first_table_only() {
    let table = |cells| el("Table", vec![el("TR", cells)]);
    let roots = vec![
        table(vec![td(0)]),
        table(vec![td(0), td(1)]),
        table(vec![td(1)]),
    ];
    let tables = run(&abcd(), roots, None);
    let tables: Vec<_> = tables.iter().map(texts).collect();
    assert_eq!(tables, [vec!["a"], vec!["", "b"]]);
}

#[test]
fn content_of_nested_sequences_is_in_one_cell() {
    let mut c = abcd();
    c.marked_contents[0].glyphs = 0..3;
    let t = el("Table", vec![el("TR", vec![td(1), td(0), td(2)])]);
    let tables = run(&c, vec![t], None);
    let glyphs = |c: &pawdf_layout::table::Cell| {
        let lines = c.layout.blocks.iter().flat_map(|b| &b.lines);
        lines.flat_map(|l| l.glyphs.clone()).collect::<Vec<_>>()
    };
    let glyphs: Vec<_> = tables[0].cells.iter().map(glyphs).collect();
    assert_eq!(glyphs, [vec![1], vec![0, 2], vec![]]);
}

#[test]
fn nested_table_repeats_content_once() {
    let inner = || el("Table", vec![el("TR", vec![td(1), td(1)])]);
    let row = vec![td(0), el("TD", vec![inner()]), el("TD", vec![inner()])];
    let tables = run(&abcd(), vec![el("Table", vec![el("TR", row)])], None);
    let tables: Vec<_> = tables.iter().map(texts).collect();
    assert_eq!(tables, [vec!["a", "b", ""], vec!["b", ""]]);
}

#[test]
fn ranges_past_the_glyphs_are_ignored() {
    let mut c = abcd();
    c.marked_contents[1].glyphs = 1..9;
    c.marked_contents[2].glyphs = 8..9;
    let t = el("Table", vec![el("TR", vec![td(0), td(1), td(2)])]);
    let tables = run(&c, vec![t], None);
    let glyphs = |c: &pawdf_layout::table::Cell| {
        let lines = c.layout.blocks.iter().flat_map(|b| &b.lines);
        lines.map(|l| l.glyphs.len()).sum::<usize>()
    };
    let glyphs: Vec<_> = tables[0].cells.iter().map(glyphs).collect();
    assert_eq!(glyphs, [1, 3, 0]);
}
