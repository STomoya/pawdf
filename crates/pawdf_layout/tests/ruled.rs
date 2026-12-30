use pawdf_layout::Error;
use pawdf_layout::pdfminer::Params;
use pawdf_layout::table::{RuledParams, Table, Tables, ruled};
use pawdf_reader::{
    Color, DiagnosticKind, FillRule, Glyph, Matrix, PageContent, Path, Point, Rect, RenderMode,
    Rotation, Segment, WritingMode,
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

/// A point given in display space, in user space.
fn pt(x: f64, y: f64) -> Point {
    Point { x, y: 300. - y }
}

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

fn path(segments: Vec<Segment>) -> Path {
    Path {
        segments,
        clip: None,
        stroke: true,
        fill: None,
        line_width: 1.,
        ctm: Matrix::IDENTITY,
        fill_color: Color::Gray(0.),
        stroke_color: Color::Gray(0.),
        fill_alpha: 1.,
        stroke_alpha: 1.,
        hidden: false,
    }
}

/// A stroked line between two display-space points.
fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Path {
    path(vec![
        Segment::MoveTo(pt(x0, y0)),
        Segment::LineTo(pt(x1, y1)),
    ])
}

/// A closed rectangle, as `re` builds it, from display-space corners.
fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Path {
    path(vec![
        Segment::MoveTo(pt(x0, y0)),
        Segment::LineTo(pt(x1, y0)),
        Segment::LineTo(pt(x1, y1)),
        Segment::LineTo(pt(x0, y1)),
        Segment::Close,
    ])
}

fn page(paths: Vec<Path>, glyphs: Vec<Glyph>) -> PageContent {
    PageContent {
        glyphs,
        paths,
        images: vec![],
        fonts: vec![],
        marked_contents: vec![],
        diagnostics: vec![],
    }
}

fn find(c: &PageContent, region: Option<(f64, f64, f64, f64)>) -> Tables {
    let region = region.map(|(x0, y0, x1, y1)| Rect { x0, y0, x1, y1 });
    ruled(
        c,
        MEDIA,
        Rotation::R0,
        &DISPLAY,
        region,
        &RuledParams::default(),
        &Params::default(),
    )
    .unwrap()
}

fn tables(c: &PageContent, region: Option<(f64, f64, f64, f64)>) -> Vec<Table> {
    let t = find(c, region);
    assert_eq!(t.diagnostics, []);
    t.tables
}

/// `(row, col, row_span, col_span, text)` per cell.
fn grid(t: &Table) -> Vec<(usize, usize, usize, usize, String)> {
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
            (c.row, c.col, c.row_span, c.col_span, text)
        })
        .collect()
}

fn s(t: &str) -> String {
    t.into()
}

fn r(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// Rules at y = 10, 30, 50 and x = 10, 60, 110: two rows and two columns.
fn two_by_two() -> Vec<Path> {
    vec![
        line(10., 10., 110., 10.),
        line(10., 30., 110., 30.),
        line(10., 50., 110., 50.),
        line(10., 10., 10., 50.),
        line(60., 10., 60., 50.),
        line(110., 10., 110., 50.),
    ]
}

fn abcd() -> Vec<Glyph> {
    vec![
        glyph("a", 20., 12.),
        glyph("b", 70., 12.),
        glyph("c", 20., 32.),
        glyph("d", 70., 32.),
    ]
}

#[test]
fn ruled_grid() {
    let got = tables(&page(two_by_two(), abcd()), None);
    assert_eq!(got.len(), 1);
    let t = &got[0];
    assert_eq!((t.rows, t.cols), (2, 2));
    assert_eq!(t.bbox, r(10., 10., 110., 50.));
    assert_eq!(
        grid(t),
        [
            (0, 0, 1, 1, s("a")),
            (0, 1, 1, 1, s("b")),
            (1, 0, 1, 1, s("c")),
            (1, 1, 1, 1, s("d")),
        ]
    );
    assert_eq!(t.cells[3].bbox, Some(r(60., 30., 110., 50.)));
    assert!(t.cells.iter().all(|c| !c.header));
}

#[test]
fn rectangles_make_cells() {
    let mut cells = vec![
        rect(10., 10., 60., 30.),
        rect(60., 10., 110., 30.),
        rect(10., 30., 60., 50.),
        rect(60., 30., 110., 50.),
    ];
    // A filled-only path counts too: shaded cells have borders.
    cells[3].stroke = false;
    cells[3].fill = Some(FillRule::NonZero);
    let got = tables(&page(cells, abcd()), None);
    assert_eq!(grid(&got[0]).len(), 4);
    assert_eq!(grid(&got[0])[3].4, "d");
}

#[test]
fn merged_cell_spans_columns() {
    let mut paths = two_by_two();
    paths[4] = line(60., 30., 60., 50.);
    let got = tables(&page(paths, abcd()), None);
    assert_eq!(
        grid(&got[0]),
        [
            (0, 0, 1, 2, s("a|b")),
            (1, 0, 1, 1, s("c")),
            (1, 1, 1, 1, s("d")),
        ]
    );
}

#[test]
fn near_lines_snap_and_broken_lines_join() {
    let paths = vec![
        line(10., 10., 50., 10.),
        line(52., 11.5, 110., 11.5),
        line(10., 30., 110., 30.),
        line(10., 50., 110., 50.),
        line(10., 10., 10., 50.),
        line(61., 10., 61., 50.),
        line(110., 10., 110., 50.),
    ];
    let got = tables(&page(paths, abcd()), None);
    let t = &got[0];
    assert_eq!((t.rows, t.cols), (2, 2));
    assert_eq!(t.bbox.y0, 10.75);
}

#[test]
fn thin_filled_bar_is_a_rule() {
    let mut paths = two_by_two();
    let mut bar = rect(10., 29.75, 110., 30.25);
    bar.stroke = false;
    bar.fill = Some(FillRule::NonZero);
    paths[1] = bar;
    let got = tables(&page(paths, abcd()), None);
    assert_eq!((got[0].rows, got[0].cols), (2, 2));
}

#[test]
fn single_box_is_not_a_table() {
    assert!(tables(&page(vec![rect(10., 10., 60., 30.)], abcd()), None).is_empty());
}

#[test]
fn separate_tables_come_top_to_bottom() {
    let mut paths: Vec<Path> = two_by_two()
        .into_iter()
        .map(|mut p| {
            for s in &mut p.segments {
                if let Segment::MoveTo(q) | Segment::LineTo(q) = s {
                    q.y -= 100.;
                }
            }
            p
        })
        .collect();
    paths.extend(two_by_two());
    let text = [abcd(), vec![glyph("e", 80., 115.)]].concat();
    let got = tables(&page(paths, text), None);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].bbox.y0, 10.);
    assert_eq!(got[1].bbox.y0, 110.);
    assert_eq!(grid(&got[1])[0].4, "");
}

#[test]
fn hidden_clipped_and_curved_paths_are_skipped() {
    let mut paths = two_by_two();
    paths[4].hidden = true;
    let mut clipped = line(60., 10., 60., 50.);
    clipped.clip = Some(r(0., 0., 0., 0.));
    paths.push(clipped);
    paths.push(path(vec![
        Segment::MoveTo(pt(60., 10.)),
        Segment::CurveTo(pt(60., 20.), pt(60., 40.), pt(60., 50.)),
    ]));
    paths.push(line(60., 10., 70., 50.));
    paths.push(line(60., f64::NAN, 60., 50.));
    // Without the line at x = 60 one column is left, which is no table.
    assert_eq!(tables(&page(paths, abcd()), None), []);
}

#[test]
fn edges_are_clipped_to_the_clip_bound() {
    let mut paths = two_by_two();
    // In user space the clip keeps display y 30..50 only: the vertical at x = 60 loses its top.
    paths[4].clip = Some(r(0., 250., 300., 270.));
    // Entirely outside its clip bound: no edge.
    let mut outside = line(35., 10., 35., 50.);
    outside.clip = Some(r(200., 0., 300., 300.));
    paths.push(outside);
    let got = tables(&page(paths, abcd()), None);
    assert_eq!(grid(&got[0])[0].3, 2);
}

#[test]
fn glyph_on_a_shared_edge_goes_right_and_down() {
    let got = tables(&page(two_by_two(), vec![glyph("e", 55., 25.)]), None);
    assert_eq!(grid(&got[0])[3].4, "e");
}

#[test]
fn region_adds_a_frame_and_clips_lines() {
    let paths = vec![
        line(0., 30., 300., 30.),
        line(80., 0., 80., 300.),
        line(200., 0., 200., 300.),
    ];
    let glyphs = vec![
        glyph("a", 20., 12.),
        glyph("c", 20., 32.),
        // A word crossing the region's right edge: kept whole, in the last column.
        glyph("x", 102., 32.),
        glyph("y", 112., 32.),
        glyph("z", 250., 250.),
    ];
    let got = tables(&page(paths, glyphs), Some((110., 50., 10., 10.)));
    assert_eq!(got.len(), 1);
    let t = &got[0];
    assert_eq!(t.bbox, r(10., 10., 110., 50.));
    assert_eq!(
        grid(t),
        [
            (0, 0, 1, 1, s("a")),
            (0, 1, 1, 1, s("")),
            (1, 0, 1, 1, s("c")),
            (1, 1, 1, 1, s("xy")),
        ]
    );
}

#[test]
fn region_without_lines_is_one_cell() {
    let got = tables(&page(vec![], abcd()), Some((10., 10., 110., 50.)));
    assert_eq!(grid(&got[0]), [(0, 0, 1, 1, s("a|c|b|d"))]);
}

#[test]
fn too_many_lines_hit_the_work_limit() {
    let mut segs = Vec::new();
    for i in 0..1100 {
        let p = i as f64 * 5.;
        segs.extend([
            Segment::MoveTo(Point { x: 0., y: p }),
            Segment::LineTo(Point { x: 5500., y: p }),
            Segment::MoveTo(Point { x: p, y: 0. }),
            Segment::LineTo(Point { x: p, y: 5500. }),
        ]);
    }
    let got = find(&page(vec![path(segs)], vec![]), None);
    assert!(got.tables.is_empty());
    assert_eq!(got.diagnostics.len(), 1);
    assert_eq!(got.diagnostics[0].kind, DiagnosticKind::LayoutLimit);
}

#[test]
fn bad_settings_are_rejected() {
    let c = page(vec![], vec![]);
    let run = |ruling: RuledParams, region: Option<Rect>| {
        ruled(
            &c,
            MEDIA,
            Rotation::R0,
            &DISPLAY,
            region,
            &ruling,
            &Params::default(),
        )
    };
    let neg = RuledParams {
        join_tolerance: -1.,
        ..RuledParams::default()
    };
    assert_eq!(
        run(neg, None),
        Err(Error::InvalidParam {
            name: "join_tolerance"
        })
    );
    let nan = RuledParams {
        edge_min_length: f64::NAN,
        ..RuledParams::default()
    };
    assert!(run(nan, None).is_err());
    assert_eq!(
        run(RuledParams::default(), Some(r(f64::NAN, 0., 1., 1.))),
        Err(Error::InvalidParam { name: "region" })
    );
}

#[test]
fn side_by_side_tables_come_left_to_right() {
    let mut paths: Vec<Path> = two_by_two()
        .into_iter()
        .map(|mut p| {
            for s in &mut p.segments {
                if let Segment::MoveTo(q) | Segment::LineTo(q) = s {
                    q.x += 150.;
                }
            }
            p
        })
        .collect();
    paths.extend(two_by_two());
    let text = [abcd(), vec![glyph("e", 180., 15.)]].concat();
    let got = tables(&page(paths, text), None);
    assert_eq!(got.len(), 2);
    assert_eq!((got[0].bbox.x0, got[1].bbox.x0), (10., 160.));
}

#[test]
fn missing_corner_leaves_no_cell() {
    let mut paths = two_by_two();
    paths[2] = line(10., 50., 60., 50.);
    paths[5] = line(110., 10., 110., 30.);
    let got = tables(&page(paths, abcd()), None);
    assert_eq!(
        grid(&got[0]),
        [
            (0, 0, 1, 1, s("a")),
            (0, 1, 1, 1, s("b")),
            (1, 0, 1, 1, s("c")),
        ]
    );
}

#[test]
fn column_of_crossings_hits_the_work_limit() {
    // One vertical rule crossed by short horizontal ones: no cells, but the search below each
    // crossing scans the rest of the column.
    let mut segs = vec![
        Segment::MoveTo(Point { x: 10., y: 0. }),
        Segment::LineTo(Point { x: 10., y: 20000. }),
    ];
    for i in 0..4200 {
        let y = i as f64 * 4.;
        segs.extend([
            Segment::MoveTo(Point { x: 0., y }),
            Segment::LineTo(Point { x: 20., y }),
        ]);
    }
    let got = find(&page(vec![path(segs)], vec![]), None);
    assert!(got.tables.is_empty());
    assert_eq!(got.diagnostics.len(), 1);
    assert_eq!(got.diagnostics[0].kind, DiagnosticKind::LayoutLimit);
}

#[test]
fn fill_closes_open_subpaths() {
    // Neither subpath is closed: the fill adds the right side (at the second `m`) and the middle
    // rule (at the end). The diagonals are ignored.
    let mut frame = path(vec![
        Segment::MoveTo(pt(110., 10.)),
        Segment::LineTo(pt(10., 10.)),
        Segment::LineTo(pt(10., 50.)),
        Segment::LineTo(pt(110., 50.)),
        Segment::MoveTo(pt(10., 30.)),
        Segment::LineTo(pt(60., 40.)),
        Segment::LineTo(pt(110., 30.)),
    ]);
    frame.stroke = false;
    frame.fill = Some(FillRule::NonZero);
    let got = tables(&page(vec![frame, line(60., 10., 60., 50.)], abcd()), None);
    assert_eq!((got[0].rows, got[0].cols), (2, 2));
}

#[test]
fn snapping_equal_positions_keeps_them_exact() {
    // Summing pos / 11 eleven times gives 29.999999999999996 and 50.00000000000001, which the
    // verticals ending at exactly 30 and 50 would miss with no intersection tolerance.
    let mut paths = vec![];
    for _ in 0..11 {
        paths.push(line(10., 30., 110., 30.));
        paths.push(line(10., 50., 110., 50.));
    }
    paths.extend([
        line(10., 40., 110., 40.),
        line(10., 30., 10., 50.),
        line(60., 30., 60., 50.),
        line(110., 30., 110., 50.),
    ]);
    let params = RuledParams {
        intersection_tolerance: 0.,
        ..RuledParams::default()
    };
    let got = ruled(
        &page(paths, abcd()),
        MEDIA,
        Rotation::R0,
        &DISPLAY,
        None,
        &params,
        &Params::default(),
    )
    .unwrap();
    assert_eq!(got.tables[0].bbox, r(10., 30., 110., 50.));
}

#[test]
fn infinite_clip_bound_hides_the_path() {
    // 0 × -inf makes the clip's display y range NaN while its x range stays usable, so the
    // vertical at x = 60 would otherwise escape clipping along y.
    let mut paths = two_by_two();
    paths[4].clip = Some(r(f64::NEG_INFINITY, 250., 300., 270.));
    // Without the line at x = 60 one column is left, which is no table.
    assert_eq!(tables(&page(paths, abcd()), None), []);
}

#[test]
fn edge_touching_the_region_from_outside_is_dropped() {
    // The vertical at x = 61 only touches the region's bottom; it must not pull the one at
    // x = 60 toward it when snapping.
    let mut paths = two_by_two();
    paths.push(line(61., 50., 61., 80.));
    let got = tables(&page(paths, abcd()), Some((10., 10., 110., 50.)));
    assert_eq!(got[0].cells[0].bbox, Some(r(10., 10., 60., 30.)));
}

#[test]
fn collinear_pieces_at_crossings_stay_cheap() {
    // Unjoined collinear pieces all reach the crossings near them, so each crossing lists every
    // piece many times over; comparing those lists must stay within the work limit.
    let p = |x: f64, y: f64| Point { x, y };
    let mut segs = vec![];
    for i in 0..250 {
        let o = i as f64 * 2.;
        for c in [0., 100_000.] {
            segs.extend([
                Segment::MoveTo(p(c, o)),
                Segment::LineTo(p(c, o + 1.)),
                Segment::MoveTo(p(c, 100_000. + o)),
                Segment::LineTo(p(c, 100_000. + o + 1.)),
                Segment::MoveTo(p(o, c)),
                Segment::LineTo(p(o + 1., c)),
                Segment::MoveTo(p(100_000. + o, c)),
                Segment::LineTo(p(100_000. + o + 1., c)),
            ]);
        }
    }
    let params = RuledParams {
        snap_tolerance: 0.,
        join_tolerance: 0.,
        edge_min_length: 0.,
        intersection_tolerance: 1000.,
    };
    let got = ruled(
        &page(vec![path(segs)], vec![]),
        MEDIA,
        Rotation::R0,
        &DISPLAY,
        None,
        &params,
        &Params::default(),
    )
    .unwrap();
    assert!(got.tables.is_empty());
    assert_eq!(got.diagnostics, []);
}

/// Glyphs side by side from `(x, y)`.
fn word(text: &str, x: f64, y: f64) -> Vec<Glyph> {
    let at = |(i, c): (usize, char)| glyph(&c.to_string(), x + 10. * i as f64, y);
    text.chars().enumerate().map(at).collect()
}

/// Lines across the page at these heights.
fn rules(ys: &[f64]) -> Vec<Path> {
    ys.iter().map(|&y| line(10., y, 290., y)).collect()
}

/// A row of one-letter cells at x = 20, 120 and 220; a space leaves its place empty.
fn row(cells: &str, y: f64) -> Vec<Glyph> {
    let at = |(i, c): (usize, char)| glyph(&c.to_string(), 20. + 100. * i as f64, y);
    let shown = cells.chars().enumerate().filter(|(_, c)| *c != ' ');
    shown.map(at).collect()
}

fn texts(t: &Table) -> Vec<String> {
    let mut rows = vec![String::new(); t.rows];
    for (row, _, _, _, text) in grid(t) {
        rows[row] += &format!("{text};");
    }
    rows
}

#[test]
fn horizontal_lines_alone_make_a_table() {
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("d f", 50.),
        row("ghi", 65.),
    ];
    let got = tables(&page(rules(&[10., 30., 90.]), text.concat()), None);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].rows, got[0].cols), (4, 3));
    assert_eq!(texts(&got[0]), ["A;B;C;", "a;b;c;", "d;;f;", "g;h;i;"]);
    assert_eq!(got[0].bbox, r(10., 10., 290., 90.));
    assert_eq!(got[0].cells[0].bbox, Some(r(10., 10., 75., 30.)));
    assert_eq!(got[0].cells[7].bbox, Some(r(75., 47.5, 175., 62.5)));
    assert!(got[0].cells.iter().all(|c| !c.header));
}

#[test]
fn title_over_two_columns_spans_them() {
    let text = [
        word("overtwocolumns", 120., 15.),
        row("ABC", 30.),
        row("abc", 55.),
        row("def", 70.),
        row("ghi", 85.),
    ];
    let got = tables(&page(rules(&[10., 50., 110.]), text.concat()), None);
    let cells = grid(&got[0]);
    assert_eq!(cells[0], (0, 0, 1, 1, s("")));
    assert_eq!(cells[1], (0, 1, 1, 2, s("overtwocolumns")));
    assert_eq!(cells.len(), 14);
}

#[test]
fn text_beside_a_title_in_its_last_column_is_no_table() {
    let text = [
        word("overtwocols", 120., 15.),
        word("x", 260., 15.),
        row("ABC", 30.),
        row("abc", 55.),
        row("def", 70.),
        row("ghi", 85.),
    ];
    let c = page(rules(&[10., 50., 110.]), text.concat());
    assert_eq!(tables(&c, None), []);
}

#[test]
fn text_between_two_tables_of_one_width_is_in_neither() {
    let body = |y: f64| [row("abc", y), row("def", y + 15.), row("ghi", y + 30.)].concat();
    let prose = |y| word("onelineofaparagraphhere", 20., y);
    let ys = [10., 60., 110., 160.];
    let text = [body(12.), prose(65.), prose(80.), body(112.)].concat();
    let got = tables(&page(rules(&ys), text), None);
    let boxes: Vec<Rect> = got.iter().map(|t| t.bbox).collect();
    assert_eq!(boxes, [r(10., 10., 290., 60.), r(10., 110., 290., 160.)]);
}

#[test]
fn unclear_text_between_lines_is_no_table() {
    let ys = [10., 30., 90.];
    let two = ["A B", "a b", "c d", "e f"].map(String::from);
    let lone = ["A C", "a c", "d f", "  h"].map(String::from);
    for (name, rows) in [("two columns", two), ("two columns, a row alone", lone)] {
        let y = [15., 35., 50., 65.];
        let text: Vec<Glyph> = rows.iter().zip(y).flat_map(|(r, y)| row(r, y)).collect();
        assert_eq!(tables(&page(rules(&ys), text), None), [], "{name}");
    }
    let prose = |y| {
        [
            word("aaaaaaaaaa", 15., y),
            word("bbbbbbbbbb", 145., y),
            row("  ", y),
        ]
    };
    let prose = |y: f64| [prose(y).concat(), word("c", 275., y)].concat();
    let text = [15., 35., 50., 65.].map(prose).concat();
    assert_eq!(
        tables(&page(rules(&ys), text), None),
        [],
        "prose in columns"
    );
    let mostly_lone = [
        row("abc", 15.),
        row("def", 35.),
        row("ghi", 50.),
        row("  j", 65.),
        row("  k", 80.),
        row("  l", 95.),
    ];
    let c = page(rules(&[10., 30., 110.]), mostly_lone.concat());
    assert_eq!(tables(&c, None), [], "mostly rows of one cell");
}

#[test]
fn vertical_line_in_a_strip_leaves_it_out() {
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
    ];
    let mut paths = rules(&[10., 30., 90.]);
    paths.push(line(160., 32., 160., 88.));
    assert_eq!(tables(&page(paths, text.concat()), None), []);
}

#[test]
fn table_inside_a_ruled_table_is_left_out() {
    let mut paths = rules(&[10., 30., 90.]);
    for y in [2., 100., 150.] {
        paths.push(line(2., y, 298., y));
    }
    paths.extend([line(2., 2., 2., 150.), line(298., 2., 298., 150.)]);
    paths.push(line(150., 100., 150., 150.));
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
    ];
    let got = tables(&page(paths, text.concat()), None);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].bbox, r(2., 2., 298., 150.));
}

#[test]
fn tables_of_both_kinds_come_top_to_bottom() {
    let mut paths = rules(&[10., 30., 90.]);
    let down = |x| line(x, 120., x, 160.);
    paths.extend([120., 140., 160.].map(|y| line(10., y, 110., y)));
    paths.extend([10., 60., 110.].map(down));
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
        word("w", 20., 125.),
        word("x", 70., 125.),
    ];
    let got = tables(&page(paths, text.concat()), None);
    let tops: Vec<f64> = got.iter().map(|t| t.bbox.y0).collect();
    assert_eq!(tops, [10., 120.]);
}

#[test]
fn region_does_not_look_for_columns() {
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
    ];
    let c = page(rules(&[10., 30., 90.]), text.concat());
    let got = tables(&c, Some((10., 10., 290., 90.)));
    assert_eq!((got[0].rows, got[0].cols), (2, 1));
}

#[test]
fn false_grids_are_left_out() {
    let grid = |xs: &[f64], ys: &[f64]| -> Vec<Path> {
        let (x0, x1) = (xs[0], xs[xs.len() - 1]);
        let (y0, y1) = (ys[0], ys[ys.len() - 1]);
        let across = ys.iter().map(|&y| line(x0, y, x1, y));
        let down = xs.iter().map(|&x| line(x, y0, x, y1));
        across.chain(down).collect()
    };
    let one_column = grid(&[10., 60.], &[10., 30., 50.]);
    let one_row = grid(&[10., 60., 110.], &[10., 30.]);
    let turned = abcd().into_iter().map(|mut g| {
        (g.matrix.a, g.matrix.b, g.matrix.c, g.matrix.d) = (0., 1., -1., 0.);
        g
    });
    let turned: Vec<Glyph> = turned.collect();
    for (name, paths, text) in [
        ("one column", one_column, abcd()),
        ("one row", one_row, abcd()),
        ("turned text", two_by_two(), turned),
        ("no text", two_by_two(), vec![]),
    ] {
        assert_eq!(tables(&page(paths, text), None), [], "{name}");
    }
}

#[test]
fn too_much_text_between_lines_hits_the_work_limit() {
    let ys: Vec<f64> = (0..3000).map(|i| 200. + 4. * i as f64).collect();
    let mut paths = rules(&ys);
    paths.extend(two_by_two());
    let text: Vec<Glyph> = (0..3000)
        .map(|i| glyph("a", 20., 200. + 4. * i as f64))
        .collect();
    let got = find(&page(paths, [abcd(), text].concat()), None);
    assert_eq!(got.tables.len(), 1);
    let kinds: Vec<_> = got.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::LayoutLimit]);
}

#[test]
fn too_many_cells_hit_the_limit() {
    let mut text = Vec::new();
    for i in 0..750 {
        let (x, y) = (40. * i as f64, 12. + 15. * i as f64);
        text.extend([glyph("a", x, y), glyph("b", x + 100000., y)]);
    }
    let wide = |y| line(-10., y, 200000., y);
    let paths = vec![wide(0.), wide(10.), wide(20000.)];
    let got = find(&page(paths, text), None);
    assert_eq!(got.tables, []);
    // Grouping the text hits its own limit first.
    let kinds: Vec<_> = got.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::LayoutLimit; 2]);
}

#[test]
fn table_needs_three_lines_of_one_width_and_three_rows() {
    let four = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
    ];
    let c = page(rules(&[10., 90.]), four.concat());
    assert_eq!(tables(&c, None), [], "two lines");
    let mut paths = rules(&[10., 30.]);
    paths.push(line(10., 90., 250., 90.));
    let c = page(paths, four.concat());
    assert_eq!(tables(&c, None), [], "a shorter line");
    let two = [row("ABC", 15.), row("abc", 35.)];
    let c = page(rules(&[10., 30., 50.]), two.concat());
    assert_eq!(tables(&c, None), [], "two rows");
}

#[test]
fn turned_text_between_lines_is_in_no_table() {
    let rows = [("ABC", 15.), ("abc", 35.), ("def", 50.), ("ghi", 65.)];
    let mut text = rows.map(|(t, y)| row(t, y)).concat();
    let paths = || rules(&[10., 30., 90.]);
    text[4].matrix = Matrix {
        a: 0.,
        b: 1.,
        c: -1.,
        d: 0.,
        ..Matrix::IDENTITY
    };
    let got = tables(&page(paths(), text), None);
    assert_eq!(texts(&got[0]), ["A;B;C;", "a;;c;", "d;e;f;", "g;h;i;"]);
}

#[test]
fn strip_of_mostly_lone_text_is_not_in_the_table() {
    let text = [
        row("ABC", 15.),
        row("abc", 30.),
        row("def", 45.),
        row("ghi", 60.),
        row("jkl", 75.),
        row("mno", 95.),
        row("  p", 110.),
        row("  q", 125.),
    ];
    let got = tables(&page(rules(&[10., 90., 140.]), text.concat()), None);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].bbox, r(10., 10., 290., 90.));
}

#[test]
fn half_the_rows_with_one_cell_is_no_table() {
    let text = [
        row("ABC", 15.),
        row("  x", 30.),
        row("abc", 55.),
        row("  y", 70.),
        row("def", 85.),
        row("  z", 100.),
    ];
    let c = page(rules(&[10., 50., 120.]), text.concat());
    assert_eq!(tables(&c, None), []);
}

#[test]
fn many_rows_with_a_span_are_no_table() {
    let title = |y| [row("A", y), word("overtwocolumns", 120., y)].concat();
    let text = [
        title(15.),
        title(30.),
        row("abc", 55.),
        row("def", 70.),
        row("ghi", 85.),
    ];
    let c = page(rules(&[10., 50., 110.]), text.concat());
    assert_eq!(tables(&c, None), []);
}

#[test]
fn columns_come_from_the_strip_with_most_rows() {
    let text = [
        row(" BC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
    ];
    let got = tables(&page(rules(&[10., 30., 90.]), text.concat()), None);
    assert_eq!(texts(&got[0])[..2], [";B;C;", "a;b;c;"]);
}

#[test]
fn title_does_not_hide_columns_when_each_row_has_its_lines() {
    let text = [
        [row("A", 15.), word("overtwocolumns", 120., 15.)].concat(),
        row("abc", 35.),
        row("def", 55.),
        row("ghi", 75.),
    ];
    let c = page(rules(&[10., 30., 50., 70., 90.]), text.concat());
    let got = tables(&c, None);
    assert_eq!((got[0].rows, got[0].cols), (4, 3));
    assert_eq!(got[0].cells[1].col_span, 2);
}

#[test]
fn text_outside_the_lines_does_not_make_an_empty_column() {
    let narrow = |y| {
        let mut g = glyph("i", 7.1, y);
        g.bbox.x1 = 7.3;
        [vec![g], word("a", 12.4, y), word("b", 120., y)].concat()
    };
    let text = [15., 35., 50., 65.].map(narrow).concat();
    assert_eq!(tables(&page(rules(&[10., 30., 90.]), text), None), []);
}

#[test]
fn space_stays_in_its_cell() {
    let mut space = glyph(" ", 30., 35.);
    space.bbox.x1 = 34.;
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        vec![space, glyph("z", 34., 35.)],
        row("def", 50.),
        row("ghi", 65.),
    ];
    let got = tables(&page(rules(&[10., 30., 90.]), text.concat()), None);
    assert_eq!(got[0].cells[3].layout.blocks[0].lines[0].glyphs, [3, 6, 7]);
}

#[test]
fn overlapping_areas_give_one_table() {
    let mut paths = rules(&[10., 30., 90.]);
    paths.extend([20., 100., 160.].map(|y| line(10., y, 700., y)));
    let right = |y| row("xyz", y).into_iter().map(move |g| moved(g, 400.));
    let text = [
        [row("ABC", 15.), row("abc", 35.), row("def", 50.)].concat(),
        [row("ghi", 105.), row("jkl", 120.), row("mno", 135.)].concat(),
        [40., 60.].into_iter().flat_map(right).collect(),
    ];
    let got = tables(&page(paths, text.concat()), None);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].bbox, r(10., 10., 290., 90.));
}

fn moved(mut g: Glyph, by: f64) -> Glyph {
    g.bbox.x0 += by;
    g.bbox.x1 += by;
    g
}

#[test]
fn grid_inside_a_cell_does_not_repeat_its_text() {
    let outer = [
        [2., 120., 200.].map(|y| line(2., y, 298., y)),
        [2., 150., 298.].map(|x| line(x, 2., x, 200.)),
    ];
    let paths = [two_by_two(), outer.concat()].concat();
    let got = tables(&page(paths, abcd()), None);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].bbox, r(2., 2., 298., 200.));
}

#[test]
fn wider_lines_around_a_table_do_not_hide_it() {
    let mut paths = rules(&[100., 120., 180.]);
    paths.extend([20., 40., 280.].map(|y| line(0., y, 400., y)));
    let text = [
        [45., 60., 75.].map(|y| word("prose", 20., y)).concat(),
        row("ABC", 105.),
        row("abc", 125.),
        row("def", 140.),
        row("ghi", 155.),
        [200., 215., 230.].map(|y| word("prose", 20., y)).concat(),
    ];
    let got = tables(&page(paths, text.concat()), None);
    assert_eq!(got.len(), 1);
    assert_eq!(texts(&got[0]), ["A;B;C;", "a;b;c;", "d;e;f;", "g;h;i;"]);
}

#[test]
fn label_between_two_rows_does_not_join_them() {
    let text = [
        row("ABC", 15.),
        row(" bc", 35.),
        row("x", 40.),
        row(" ef", 45.),
        row("ghi", 65.),
    ];
    let got = tables(&page(rules(&[10., 30., 90.]), text.concat()), None);
    assert_eq!(texts(&got[0]), ["A;B;C;", "x;b;c;", ";e;f;", "g;h;i;"]);
}

#[test]
fn text_inside_many_lines_hits_the_work_limit() {
    let around = |k: i32| {
        let by = 8. * f64::from(k);
        [-by - 9., -by - 5., 1010. + by].map(|y| line(-by, y, 1100. + by, y))
    };
    let paths = (0..30).flat_map(around).collect();
    let text = (0..10000)
        .map(|i| {
            glyph(
                "a",
                20. + 10. * f64::from(i % 100),
                10. * f64::from(i / 100),
            )
        })
        .collect();
    let got = find(&page(paths, text), None);
    let kinds: Vec<_> = got.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::LayoutLimit]);
}

#[test]
fn header_with_many_rows_does_not_hide_columns() {
    let header = [
        [row("M", 15.), word("overtwocolumns", 120., 15.)].concat(),
        row("ABC", 30.),
        row("DEF", 45.),
    ];
    let body = |ys: [f64; 3]| [row("abc", ys[0]), row("def", ys[1]), row("ghi", ys[2])].concat();
    let one_strip = (vec![10., 60., 110.], body([65., 80., 95.]));
    let line_under_each = (vec![10., 60., 80., 100., 120.], body([65., 85., 105.]));
    for (ys, body) in [one_strip, line_under_each] {
        let text = [header.concat(), body].concat();
        let got = tables(&page(rules(&ys), text), None);
        assert_eq!((got[0].rows, got[0].cols), (6, 3), "{ys:?}");
        assert_eq!(got[0].cells[1].col_span, 2, "{ys:?}");
    }
}

#[test]
fn row_across_columns_below_the_body_spans_them() {
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 50.),
        row("ghi", 65.),
        [row("T", 95.), word("overtwocolumns", 120., 95.)].concat(),
    ];
    let got = tables(&page(rules(&[10., 30., 90., 110.]), text.concat()), None);
    assert_eq!((got[0].rows, got[0].cols), (5, 3));
    assert_eq!(got[0].cells[13].col_span, 2);
}

#[test]
fn one_short_row_does_not_decide_the_columns() {
    let text = [
        row("ABC", 15.),
        row("abc", 35.),
        row("def", 55.),
        row(" hi", 75.),
    ];
    let c = page(rules(&[10., 30., 50., 70., 90.]), text.concat());
    let got = tables(&c, None);
    assert_eq!((got[0].rows, got[0].cols), (4, 3));
}
