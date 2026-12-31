mod common;

use common::K::{El, Mc};
use common::{cell, h, m, p, runs, t, table, tb, ti};
use pawdf_export::{Error, Node, Options, PageExport, html, markdown};
use pawdf_reader::{DiagnosticKind, Rect};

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

/// Rules at x = 50, 150, 250 and y = 400, 420, 440.
const GRID: &str = "50 400 m 250 400 l S 50 420 m 250 420 l S 50 440 m 250 440 l S \
                    50 400 m 50 440 l S 150 400 m 150 440 l S 250 400 m 250 440 l S ";

/// `/Im1` or `/Im2` over a box.
fn draw(name: &str, x: u32, y: u32, w: u32, h: u32) -> String {
    format!("q {w} 0 0 {h} {x} {y} cm /{name} Do Q ")
}

fn images(e: &PageExport) -> Vec<(Option<usize>, Rect)> {
    let image = |n: &Node| match n {
        Node::Image { index, bbox, .. } => Some((*index, *bbox)),
        _ => None,
    };
    e.nodes.iter().filter_map(image).collect()
}

#[test]
fn ruled_table_replaces_its_text() {
    let c = [
        GRID,
        &t(10, 50, 460, "Above"),
        &t(10, 55, 425, "a"),
        &t(10, 155, 425, "b"),
        &t(10, 55, 405, "c"),
        &t(10, 155, 405, "d"),
        &t(10, 50, 370, "Below"),
    ]
    .concat();
    let cells = vec![
        cell(0, 0, "a"),
        cell(0, 1, "b"),
        cell(1, 0, "c"),
        cell(1, 1, "d"),
    ];
    assert_eq!(
        export(&c).nodes,
        [p("Above"), table(2, 2, cells), p("Below")]
    );
}

#[test]
fn frames_and_empty_grids_are_not_tables() {
    assert_eq!(export(GRID).nodes, []);
    let frame = "50 400 200 20 re S 50 420 200 20 re S ";
    let c = [frame, &t(10, 55, 425, "Note"), &t(10, 55, 405, "text")].concat();
    let out = html(&export(&c).nodes);
    assert!(!out.contains("<table>"), "{out}");
    assert!(out.contains("Note") && out.contains("text"), "{out}");
}

#[test]
fn image_sits_between_paragraphs() {
    let c = [
        t(10, 50, 700, "Before"),
        draw("Im1", 50, 500, 200, 100),
        t(10, 50, 450, "After"),
    ]
    .concat();
    let image = Node::Image {
        index: Some(0),
        bbox: Rect {
            x0: 50.,
            y0: 200.,
            x1: 250.,
            y1: 300.,
        },
        alt: None,
    };
    assert_eq!(export(&c).nodes, [p("Before"), image, p("After")]);
}

#[test]
fn clipped_image_box_is_its_visible_part() {
    let c = format!("50 500 100 100 re W n {}", draw("Im1", 50, 500, 200, 100));
    let want = Rect {
        x0: 50.,
        y0: 200.,
        x1: 150.,
        y1: 300.,
    };
    assert_eq!(images(&export(&c)), [(Some(0), want)]);
}

#[test]
fn decoration_is_skipped() {
    let c = [
        draw("Im2", 50, 500, 200, 100),
        draw("Im1", 50, 500, 10, 10),
        "q 0 0 40 40 re W n ".into(),
        draw("Im1", 50, 500, 200, 100),
        "Q ".into(),
        draw("Im1", 50, 500, 200, 100),
    ]
    .concat();
    let found = images(&export(&c));
    assert_eq!(found.iter().map(|i| i.0).collect::<Vec<_>>(), [Some(3)]);
}

#[test]
fn turned_text_is_read_upright_and_is_no_heading() {
    let stamp = |matrix: &str| format!("BT /F1 1 Tf {matrix} Tm (side stamp text) Tj ET ");
    for matrix in [
        "0 20 -20 0 30 300",
        "0 -20 20 0 30 700",
        "-20 0 0 -20 500 300",
    ] {
        let out = export(&[stamp(matrix), body(90, 700, 3)].concat());
        assert!(out.nodes.contains(&p("side stamp text")), "{out:?}");
        assert_eq!(out.nodes.len(), 2, "{out:?}");
    }
}

#[test]
fn grid_of_turned_text_is_not_a_table() {
    let word = |x, y| format!("BT /F1 1 Tf 0 6 -6 0 {x} {y} Tm (word) Tj ET ");
    let c = [GRID, &word(100, 402), &word(200, 422), &body(50, 700, 2)].concat();
    let out = html(&export(&c).nodes);
    assert!(!out.contains("<table>"), "{out}");
    assert_eq!(out.matches("word").count(), 2, "{out}");
}

#[test]
fn heading_tight_above_its_paragraph_is_split_off() {
    let c = [t(14, 50, 700, "Section title"), body(50, 687, 3)].concat();
    let out = export(&c);
    assert_eq!(out.nodes[0], h(1, "Section title"));
    assert_eq!(out.nodes.len(), 2, "{out:?}");
}

/// Shows `s` going up the page from `(x, y)`.
fn up(size: u32, x: u32, y: u32, s: &str) -> String {
    format!("BT /F1 1 Tf 0 {size} -{size} 0 {x} {y} Tm ({s}) Tj ET ")
}

#[test]
fn sideways_page_keeps_its_reading_order() {
    let long = "a second line that is much longer";
    let c = [
        up(10, 100, 50, "first"),
        up(10, 300, 50, long),
        up(10, 500, 50, "third"),
    ];
    let want = [p("first"), p(long), p("third")];
    assert_eq!(export(&c.concat()).nodes, want);
}

#[test]
fn text_upright_on_a_rotated_page_is_not_turned() {
    let c = [
        up(24, 100, 50, "Big Title"),
        up(10, 200, 50, "a line of plain body text"),
    ]
    .concat();
    let out = common::export(&common::rotated(90, &[&c], "", &[]), 0);
    assert_eq!(
        out.nodes,
        [h(1, "Big Title"), p("a line of plain body text")]
    );
}

#[test]
fn turned_table_header_is_read_upright() {
    let c = [
        &GRID.replace("440", "480"),
        &up(8, 70, 425, "turned"),
        &t(10, 155, 425, "other header"),
        &t(10, 55, 405, "left cell"),
        &t(10, 155, 405, "right cell"),
    ];
    let c: String = c.map(String::as_str).concat();
    let [Node::Table(t)] = &export(&c).nodes[..] else {
        panic!("{:?}", export(&c));
    };
    assert_eq!(t.cells[0].text, "turned");
}

#[test]
fn slanted_text_is_whole_and_is_no_heading() {
    let slanted = |size: f64, angle: f64, x: u32, y: u32, s: &str| {
        let (b, a) = angle.to_radians().sin_cos();
        let (a, b) = (size * a, size * b);
        format!(
            "BT /F1 1 Tf {a:.4} {b:.4} {:.4} {a:.4} {x} {y} Tm ({s}) Tj ET ",
            -b
        )
    };
    for angle in [30., 45., 60., -45.] {
        let out = export(&[slanted(60., angle, 100, 400, "DRAFT"), body(50, 700, 3)].concat());
        assert_eq!(out.nodes.len(), 2, "{angle}: {out:?}");
        assert!(out.nodes.contains(&p("DRAFT")), "{angle}: {out:?}");
    }
    let ticks = [
        slanted(8., 45., 100, 100, "Jan"),
        slanted(8., 45., 130, 100, "Feb"),
    ];
    assert_eq!(export(&ticks.concat()).nodes, [p("Jan"), p("Feb")]);
}

#[test]
fn bold_line_is_a_heading() {
    for below in [670, 688] {
        let out = export(&[tb(10, 50, 700, "Encoders"), body(50, below, 3)].concat());
        assert_eq!(out.nodes[0], h(1, "Encoders"), "{below}");
        assert_eq!(out.nodes.len(), 2, "{out:?}");
        assert_eq!(headings(&out).len(), 1);
    }
}

#[test]
fn bold_words_in_a_line_stay() {
    let line =
        "BT /F1 10 Tf 50 700 Td (Plain and ) Tj /F2 10 Tf (bold) Tj /F1 10 Tf ( words) Tj ET ";
    let out = export(&[line, &body(50, 670, 3)].concat());
    assert_eq!(out.nodes[0], p("Plain and bold words"));
    assert!(headings(&out).is_empty());
}

#[test]
fn four_bold_lines_are_a_paragraph() {
    let bold: String = (0..4).map(|i| tb(10, 50, 700 - 12 * i, "bold")).collect();
    let out = export(&[bold, body(50, 500, 6)].concat());
    assert_eq!(out.nodes[0], p("bold bold bold bold"));
    assert!(headings(&out).is_empty());
}

#[test]
fn mostly_bold_text_has_no_bold_headings() {
    let bold = body(50, 600, 6).replace("/F1", "/F2");
    let c = [tb(10, 50, 700, "Encoders"), bold, body(50, 400, 2)].concat();
    assert!(headings(&export(&c)).is_empty());
    let large = [tb(14, 50, 700, "Encoders"), c].concat();
    assert_eq!(headings(&export(&large)), [&h(1, "Encoders")]);
}

#[test]
fn bold_text_smaller_than_the_body_is_no_heading() {
    let out = export(&[tb(9, 50, 700, "Encoders"), body(50, 670, 3)].concat());
    assert!(headings(&out).is_empty(), "{out:?}");
}

#[test]
fn bold_captions_contents_and_values_are_no_headings() {
    for text in [
        "Table 5 Entries",
        "Figure H.1 Flow",
        "Table Annex L.1 Rules",
        "Scope ........ 4",
        "Scope . . . . 4",
        "28.4",
        "28.4 x",
    ] {
        let out = export(&[tb(10, 50, 700, text), body(50, 670, 3)].concat());
        assert_eq!(out.nodes[0], p(text));
        assert!(headings(&out).is_empty(), "{out:?}");
    }
}

#[test]
fn bold_column_titles_are_no_headings() {
    let titles = |xs: &[u32]| -> String { xs.iter().map(|x| tb(10, *x, 700, "Title")).collect() };
    let three = export(&[titles(&[50, 250, 450]), body(50, 600, 3)].concat());
    assert!(headings(&three).is_empty(), "{three:?}");
    let two = export(&[titles(&[50, 350]), body(50, 600, 3)].concat());
    assert_eq!(headings(&two).len(), 2, "{two:?}");
}

#[test]
fn turned_bold_text_is_no_heading() {
    let c = up(10, 20, 300, "Encoders").replace("/F1", "/F2");
    let out = export(&[c, body(50, 670, 3)].concat());
    assert!(headings(&out).is_empty(), "{out:?}");
}

#[test]
fn number_joins_its_title() {
    let large = [t(14, 50, 700, "1"), t(14, 90, 700, "Introduction")].concat();
    let bold = [tb(10, 50, 700, "1"), tb(10, 85, 700, "Introduction")].concat();
    for c in [large, bold] {
        let out = export(&[c, body(50, 600, 3)].concat());
        assert_eq!(out.nodes[0], h(1, "1 Introduction"));
        assert_eq!(out.nodes.len(), 2, "{out:?}");
    }
}

#[test]
fn numbers_join_only_a_title_beside_them() {
    let bold = |x, y, s| tb(10, x, y, s);
    for (c, want) in [
        // A table's value beside a heading in the next column.
        (
            [bold(50, 700, "28.4"), bold(320, 700, "Results")],
            "Results",
        ),
        (
            [bold(50, 700, "2"), bold(85, 700, "5 Training")],
            "5 Training",
        ),
        ([bold(50, 700, "2"), bold(85, 680, "Results")], "Results"),
        ([bold(50, 700, "2"), bold(85, 720, "Results")], "Results"),
        ([t(10, 50, 700, "2"), bold(85, 700, "Results")], "Results"),
        ([t(14, 50, 700, "2"), bold(85, 700, "Results")], "Results"),
        ([bold(50, 700, "Results"), bold(120, 700, "2")], "Results"),
    ] {
        let out = export(&[&c.concat(), &body(50, 600, 3)[..]].concat());
        assert_eq!(headings(&out), [&h(1, want)], "{out:?}");
    }
}

#[test]
fn wrapped_numbered_title_is_one_heading() {
    let c = [
        tb(10, 50, 700, "3.1 A longer title that wraps"),
        tb(10, 72, 688, "onto a line"),
        body(50, 600, 3),
    ];
    let out = export(&c.concat());
    assert_eq!(
        headings(&out),
        [&h(2, "3.1 A longer title that wraps onto a line")]
    );
    assert_eq!(out.nodes.len(), 2, "{out:?}");
}

#[test]
fn stacked_headings_stay_apart() {
    for (x, y, second) in [
        (50, 688, "3.1 Encoder"),
        (72, 688, "3.1 Encoder"),
        (72, 660, "Encoder"),
        (400, 688, "Encoder"),
        (20, 688, "Encoder"),
    ] {
        let c = [tb(10, 50, 700, "3 The model"), tb(10, x, y, second)].concat();
        let text = headings(&export(&[c, body(50, 600, 3)].concat()))
            .iter()
            .map(|n| format!("{n:?}"))
            .collect::<String>();
        assert!(
            !text.contains("model 3.1") && !text.contains("model Enc"),
            "{text}"
        );
    }
}

#[test]
fn a_title_of_more_than_three_lines_is_not_joined() {
    let lines = (0..3).map(|i| tb(10, 72, 688 - 12 * i, "goes on"));
    let c = [tb(10, 50, 700, "3.1 A longer title that wraps")]
        .into_iter()
        .chain(lines);
    let out = export(&[c.collect(), body(50, 600, 3)].concat());
    assert_eq!(headings(&out)[0], &h(2, "3.1 A longer title that wraps"));
}

#[test]
fn number_takes_the_nearest_title() {
    let c = [
        tb(10, 50, 700, "1"),
        tb(10, 68, 700, "If"),
        tb(10, 95, 700, "Top"),
    ];
    let out = export(&[c.concat(), body(50, 600, 3)].concat());
    assert_eq!(headings(&out)[0], &h(1, "1 If"), "{out:?}");
}

#[test]
fn body_number_does_not_join() {
    let c = [
        t(10, 50, 700, "1"),
        t(10, 85, 700, "apple"),
        body(50, 600, 3),
    ];
    let out = export(&c.concat());
    assert_eq!(out.nodes[..2], [p("1"), p("apple")]);
}

#[test]
fn bold_title_with_slightly_smaller_words_is_a_heading() {
    let title = "BT /F2 11 Tf 50 700 Td (Vectors) Tj /F2 9 Tf ( coded) Tj ET ";
    let out = export(&[title, &body(50, 670, 3)].concat());
    assert_eq!(headings(&out), [&h(1, "Vectors coded")]);
}

#[test]
fn bold_value_does_not_split_its_column() {
    let c = [
        t(10, 50, 700, "26.36"),
        tb(10, 50, 688, "28.4"),
        t(10, 50, 676, "27.3"),
    ];
    let out = export(&[c.concat(), body(50, 600, 3)].concat());
    assert_eq!(out.nodes[0], p("26.36 28.4 27.3"));
}

#[test]
fn number_tight_below_a_paragraph_joins_its_title() {
    let c = [
        body(50, 700, 3),
        tb(10, 50, 664, "7.4.10 "),
        tb(10, 110, 664, "Crypt filter"),
        body(50, 600, 3),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(3, "7.4.10 Crypt filter")]);
}

#[test]
fn joined_heading_stays_below_the_text_before_it() {
    let c = [
        t(9, 50, 660, "NOTE"),
        t(9, 90, 660, "This is the text of the note"),
        tb(10, 50, 646, "7.4.1"),
        tb(10, 90, 646, "Next section"),
        body(50, 600, 3),
    ];
    let out = markdown(&export(&c.concat()).nodes);
    let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("{s} in {out}"));
    assert!(
        at("text of the note") < at("### 7.4.1 Next section"),
        "{out}"
    );
}

#[test]
fn table_value_does_not_join_the_heading_of_the_next_column() {
    let row = |y, name, value: String| [t(10, 50, y, name), value].concat();
    let left = [
        row(712, "Model A", t(10, 180, 712, "27.3")),
        row(700, "Model B", tb(10, 242, 700, "28.4")),
        body(50, 640, 6),
    ];
    let right = [tb(10, 300, 700, "Results"), body(300, 680, 9)];
    let out = export(&[left.concat(), right.concat()].concat());
    assert_eq!(headings(&out), [&h(1, "Results")], "{out:?}");
}

#[test]
fn number_joins_its_title_beside_another_column() {
    let right = [
        tb(10, 300, 700, "3.1"),
        tb(10, 335, 700, "Results"),
        body(300, 680, 9),
        body(335, 500, 2),
    ];
    let out = export(&[body(50, 712, 12), right.concat()].concat());
    assert_eq!(headings(&out), [&h(2, "3.1 Results")], "{out:?}");
}

/// A 10 pt line with one part in bold.
fn mixed(y: u32, plain: &str, bold: &str, plain_after: &str) -> String {
    format!(
        "BT /F1 10 Tf 50 {y} Td ({plain}) Tj /F2 10 Tf ({bold}) Tj /F1 10 Tf ({plain_after}) Tj ET "
    )
}

#[test]
fn bold_line_inside_a_paragraph_stays() {
    let first = t(10, 50, 700, "It has a tray that moves.");
    for (lines, want) in [
        (
            [
                mixed(700, "It has a tray. ", "Never touch the moving exam-", ""),
                tb(10, 50, 688, "ple tray while it is running at full"),
                mixed(676, "", "speed.", " Then go on with the work."),
            ],
            "example tray while it is running at full speed. Then",
        ),
        (
            [
                first.clone(),
                tb(10, 50, 688, "Never touch it while it runs at full"),
                mixed(676, "", "speed.", " Then go on with the work."),
            ],
            "moves. Never touch it while it runs at full speed. Then",
        ),
        (
            [
                first.clone(),
                tb(10, 50, 688, "Start Button"),
                t(10, 50, 676, "is what you press then."),
            ],
            "moves. Start Button is",
        ),
        (
            [
                mixed(700, "It has a tray. ", "Never touch the tray", ""),
                tb(10, 50, 688, "while it is running at full speed."),
                t(10, 50, 676, "Then go on with the work."),
            ],
            "the tray while it is running at full speed. Then",
        ),
        (
            [
                first.clone(),
                tb(10, 50, 688, "Never touch the tray made by"),
                mixed(676, "", "ACME.", " Then go on with the work."),
            ],
            "moves. Never touch the tray made by ACME. Then",
        ),
        (
            [
                t(10, 50, 700, "It has a tray that is mov-"),
                tb(10, 50, 688, "ing at full speed."),
                t(10, 50, 676, "Then go on with the work."),
            ],
            "is moving at full speed. Then",
        ),
    ] {
        let out = export(&[lines.concat(), body(50, 600, 3)].concat());
        assert!(headings(&out).is_empty(), "{out:?}");
        assert!(html(&out.nodes).contains(want), "{out:?}");
    }
}

#[test]
fn bold_title_between_tight_paragraphs_is_a_heading() {
    let after = [
        t(10, 50, 676, "The text goes on here."),
        mixed(676, "", "Start.", " The text goes on here."),
    ];
    for (i, last) in after.into_iter().enumerate() {
        // Without text above, a bold start of the next paragraph says nothing.
        let above = t(10, 50, 700, "The text ends here.").repeat(1 - i);
        let c = [above, tb(10, 50, 688, "Encoders"), last, body(50, 600, 3)];
        let out = export(&c.concat());
        assert_eq!(headings(&out), [&h(1, "Encoders")], "{out:?}");
    }
}

#[test]
fn bold_start_of_a_line_is_no_heading() {
    let out = export(
        &[
            mixed(700, "", "Residual Dropout", " We use it"),
            body(50, 670, 3),
        ]
        .concat(),
    );
    assert_eq!(out.nodes[0], p("Residual Dropout We use it"));
}

#[test]
fn long_bold_text_is_not_split_at_a_number() {
    let lines = [
        "Warning: switch the machine off",
        "and let it cool down for at least",
        "10 minutes before you open the lid",
        "to clean it, or it will burn you,",
        "and keep the children away",
    ];
    let bold = (0u32..)
        .zip(lines)
        .map(|(i, s)| tb(10, 50, 700 - 12 * i, s));
    let out = export(&[bold.collect(), body(50, 600, 9)].concat());
    assert_eq!(out.nodes[0], p(&lines.join(" ")));
}

#[test]
fn values_beside_a_heading_are_no_column_titles() {
    let row = [(50, "28.4"), (150, "41.8"), (320, "Results")].map(|(x, s)| tb(10, x, 700, s));
    let out = export(&[row.concat(), body(50, 600, 3)].concat());
    assert_eq!(headings(&out), [&h(1, "Results")], "{out:?}");
}

#[test]
fn number_set_in_another_way_does_not_join() {
    for title in [
        t(14, 90, 700, "Introduction"),
        tb(10, 90, 700, "Introduction"),
    ] {
        let c = [tb(14, 50, 700, "1"), title, body(50, 600, 3)];
        let out = export(&c.concat());
        assert_eq!(headings(&out), [&h(1, "Introduction")], "{out:?}");
    }
}

#[test]
fn number_above_its_term_joins_it() {
    let entry = |y, n, term| {
        [
            tb(10, 50, y, n),
            tb(10, 50, y - 12, term),
            t(10, 50, y - 24, "dictionary followed by bytes."),
        ]
        .concat()
    };
    let c = [
        entry(700, "3.63 ", "stream object"),
        entry(664, "3.64 ", "string object"),
        body(50, 500, 3),
    ];
    let out = export(&c.concat());
    let want = [&h(2, "3.63 stream object"), &h(2, "3.64 string object")];
    assert_eq!(headings(&out), want, "{out:?}");
}

#[test]
fn body_numbers_of_a_bold_document_do_not_join() {
    let bold = body(50, 600, 6).replace("/F1", "/F2");
    let c = [tb(10, 50, 700, "1"), tb(10, 85, 700, "apple"), bold];
    let out = export(&c.concat());
    assert_eq!(out.nodes[..2], [p("1"), p("apple")]);
}

#[test]
fn numbers_after_a_space_count() {
    let c = [
        tb(10, 50, 700, " 3 The model"),
        tb(10, 50, 688, " 3.1 Encoder"),
        body(50, 600, 3),
    ];
    let out = export(&c.concat());
    let want = [&h(1, "3 The model"), &h(2, "3.1 Encoder")];
    assert_eq!(headings(&out), want, "{out:?}");
}

#[test]
fn long_bold_texts_beside_a_heading_are_no_column_titles() {
    let long = |x| -> String {
        (0..5)
            .map(|i| tb(10, x, 724 - 12 * i, "bold text"))
            .collect()
    };
    let c = [
        tb(10, 50, 700, "Results"),
        long(250),
        long(450),
        body(50, 600, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(1, "Results")], "{out:?}");
}

#[test]
fn small_labels_beside_a_heading_are_no_column_titles() {
    let c = [
        tb(10, 50, 700, "Results"),
        tb(8, 250, 700, "Label"),
        tb(8, 450, 700, "Label"),
        body(50, 600, 3),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(1, "Results")], "{out:?}");
}

#[test]
fn number_in_the_margin_joins_its_title() {
    let text = "plain body text that goes on";
    let lines: String = (0..6).map(|i| t(10, 90, 680 - 12 * i, text)).collect();
    let c = [tb(10, 50, 700, "3.1"), tb(10, 90, 700, "Encoder"), lines];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(2, "3.1 Encoder")], "{out:?}");
}

#[test]
fn bold_lines_of_two_sizes_are_told_apart() {
    let with = |n: u32, first: &str| {
        let lines = (0..n).map(|i| match i {
            0 => tb(10, 50, 688, first),
            _ => tb(10, 50, 688 - 12 * i, "Never touch the tray"),
        });
        let c = [tb(11, 50, 700, "Safety"), lines.collect(), body(50, 500, 6)];
        let out = export(&c.concat());
        headings(&out).into_iter().cloned().collect::<Vec<_>>()
    };
    assert_eq!(with(3, "Never touch it")[0], h(1, "Safety"));
    assert_eq!(with(4, "Never touch it"), [h(1, "Safety")]);
    assert_eq!(with(1, "in all rooms")[0], h(1, "Safety"));
}

#[test]
fn bold_run_is_judged_apart_from_one_of_another_size() {
    let above = [
        t(10, 50, 712, "It has a tray."),
        tb(11, 50, 700, "Safety"),
        tb(10, 50, 688, "in all rooms"),
        body(50, 500, 6),
    ];
    let out = export(&above.concat());
    assert_eq!(headings(&out).first(), Some(&&h(1, "Safety")), "{out:?}");
    let below = [
        tb(11, 50, 700, "Safety"),
        tb(10, 50, 688, "Never touch the tray"),
        t(10, 50, 676, "while it is running."),
        body(50, 500, 6),
    ];
    let out = export(&below.concat());
    assert_eq!(headings(&out), [&h(1, "Safety")], "{out:?}");
}

const FULL: &str = "This line of the text runs all the way to the edge";

/// Each string on a line of its own, `step` below the last.
fn spaced(size: u32, x: u32, y: u32, step: u32, lines: &[&str]) -> String {
    let line = |(i, s): (usize, &&str)| t(size, x, y - step * i as u32, s);
    lines.iter().enumerate().map(line).collect()
}

#[test]
fn widely_spaced_lines_are_one_paragraph() {
    let second = "and the next one is just as long as the one before";
    let out = export(&spaced(10, 50, 700, 20, &[FULL, second, "until it ends."]));
    assert_eq!(out.nodes, [p(&format!("{FULL} {second} until it ends."))]);
}

#[test]
fn indented_two_line_paragraph_is_whole() {
    let c = [
        t(10, 50, 700, &format!("{FULL} of it.")),
        t(10, 70, 650, FULL),
        t(10, 50, 638, "and ends."),
    ];
    let want = [
        p(&format!("{FULL} of it.")),
        p(&format!("{FULL} and ends.")),
    ];
    assert_eq!(export(&c.concat()).nodes, want);
}

#[test]
fn hanging_reference_is_whole() {
    let c = [t(10, 50, 700, FULL), t(10, 80, 688, "arXiv, 2016.")];
    assert_eq!(
        export(&c.concat()).nodes,
        [p(&format!("{FULL} arXiv, 2016."))]
    );
}

#[test]
fn word_broken_between_blocks_is_joined() {
    let first = "This line of the text runs to the edge and contin-";
    let out = export(&spaced(10, 50, 700, 20, &[first, "ues here."]));
    let want = "This line of the text runs to the edge and continues here.";
    assert_eq!(out.nodes, [p(want)]);
}

#[test]
fn wrapped_heading_lines_join() {
    let title = spaced(18, 50, 700, 34, &["A long title that goes on", "below"]);
    let out = export(&[title, body(50, 600, 5)].concat());
    assert_eq!(out.nodes[0], h(1, "A long title that goes on below"));
}

#[test]
fn lines_that_do_not_go_on_stay_apart() {
    let short = "This line of the text stops well before";
    let contents = "Scope of this whole document ............ 4";
    for (why, c) in [
        ("not full", spaced(10, 50, 700, 20, &[short, FULL])),
        ("blank line", spaced(10, 50, 700, 25, &[FULL, "Next."])),
        (
            "font size",
            [t(10, 50, 700, FULL), t(8, 50, 682, "Next.")].concat(),
        ),
        (
            "heading",
            [tb(10, 50, 700, FULL), t(10, 50, 680, "Next.")].concat(),
        ),
        (
            "heading below bold words",
            [
                mixed(
                    700,
                    "This line of the text runs all the way to ",
                    "the edge",
                    "",
                ),
                tb(10, 50, 680, "Scope"),
            ]
            .concat(),
        ),
        ("contents", spaced(10, 50, 700, 20, &[contents, "Terms"])),
        ("narrow", spaced(10, 50, 700, 20, &["363k", "66.1"])),
        (
            "in the margin",
            [t(10, 150, 700, FULL), t(10, 50, 682, "Next.")].concat(),
        ),
        (
            "next column",
            [t(10, 50, 100, FULL), t(10, 320, 700, "Next.")].concat(),
        ),
    ] {
        let out = export(&c);
        assert_eq!(out.nodes.len(), 2, "{why}: {out:?}");
    }
}

#[test]
fn full_heading_does_not_take_the_next_one() {
    for next in [t(16, 50, 672, "Selecting"), t(18, 50, 670, "3.1.2")] {
        let c = [t(18, 50, 700, "A long title that goes on"), next];
        let out = export(&[c.concat(), body(50, 600, 5)].concat());
        assert_eq!(out.nodes[0], h(1, "A long title that goes on"), "{out:?}");
    }
}

#[test]
fn page_number_does_not_join_a_full_line() {
    for number in ["13", "Page 12", "- 12 -", "12 / 40"] {
        let out = export(&[t(10, 50, 60, FULL), t(10, 160, 42, number)].concat());
        assert_eq!(out.nodes, [p(FULL), p(number)]);
    }
}

#[test]
fn year_that_ends_a_reference_joins() {
    let out = export(&[t(10, 50, 700, FULL), t(10, 80, 688, "2016.")].concat());
    assert_eq!(out.nodes, [p(&format!("{FULL} 2016."))]);
}

#[test]
fn turned_lines_join_as_read() {
    let c = [up(10, 200, 50, FULL), up(10, 220, 50, "until it ends.")].concat();
    let want = [p(&format!("{FULL} until it ends."))];
    assert_eq!(export(&c).nodes, want);
    let out = common::export(&common::rotated(90, &[&c], "", &[]), 0);
    assert_eq!(out.nodes, want);
}

#[test]
fn full_line_does_not_take_the_number_of_a_heading() {
    for number in ["3.1", "A.1", "3."] {
        let c = [
            t(10, 50, 700, FULL),
            tb(10, 50, 682, number),
            tb(10, 90, 682, "Scope of it"),
            body(50, 600, 5),
        ];
        let out = export(&c.concat());
        assert_eq!(out.nodes[0], p(FULL), "{out:?}");
        assert!(
            matches!(&out.nodes[1], Node::Heading { text, .. } if *text == format!("{number} Scope of it")),
            "{out:?}"
        );
    }
}

#[test]
fn left_column_joins_beside_a_right_one() {
    let c = [
        spaced(10, 50, 700, 12, &[FULL; 3]),
        t(10, 70, 650, FULL),
        t(10, 50, 638, "and ends."),
        spaced(10, 340, 700, 12, &[FULL; 6]),
    ];
    let want = [
        p(&[FULL; 3].join(" ")),
        p(&format!("{FULL} and ends.")),
        p(&[FULL; 6].join(" ")),
    ];
    assert_eq!(export(&c.concat()).nodes, want);
}

#[test]
fn title_with_a_small_note_mark_is_a_heading() {
    let title = runs(50, 740, &[(14, false, "3 Investment"), (7, false, "7")]);
    let out = export(&[title, body(50, 700, 6)].concat());
    assert_eq!(out.nodes[0], h(1, "3 Investment7"));
}

#[test]
fn title_in_small_capitals_is_a_heading() {
    let title = [
        (14, false, "2 R"),
        (10, false, "ELATED "),
        (14, false, "W"),
        (10, false, "ORK"),
    ];
    let out = export(&[runs(50, 740, &title), body(50, 700, 6)].concat());
    assert_eq!(out.nodes[0], h(1, "2 RELATED WORK"));
}

#[test]
fn title_with_smaller_code_is_a_heading_apart_from_its_text() {
    let title = [(10, true, "2.3 Attribute "), (8, true, "draw:text-areas")];
    let out = export(&[runs(50, 712, &title), body(50, 700, 6)].concat());
    assert_eq!(out.nodes[0], h(2, "2.3 Attribute draw:text-areas"));
    assert_eq!(out.nodes.len(), 2, "{out:?}");
}

#[test]
fn a_large_letter_alone_does_not_make_a_heading() {
    let starts = [
        [
            (18, false, "T"),
            (10, false, "he text goes on after its first letter"),
        ],
        [
            (18, false, "G "),
            (10, false, "get\\(\\), 82 group\\(\\), 85"),
        ],
        [
            (18, false, "12 "),
            (10, false, "Note that the text goes on"),
        ],
        [(18, false, "G "), (10, false, "GET, 82 GROUP, 85")],
    ];
    for start in starts {
        let out = export(&[runs(50, 740, &start), body(50, 600, 6)].concat());
        assert!(headings(&out).is_empty(), "{out:?}");
    }
}

#[test]
fn title_after_a_small_letter_is_a_heading() {
    let title = [(7, true, "a "), (18, true, "Large Title")];
    let out = export(&[runs(50, 740, &title), body(50, 700, 6)].concat());
    assert_eq!(out.nodes[0], h(1, "a Large Title"));
}

#[test]
fn drop_cap_before_capitals_does_not_make_a_heading() {
    let start = [
        (24, false, "I"),
        (10, false, "N THE early days of the web there were few"),
    ];
    let out = export(&[runs(50, 740, &start), body(50, 600, 6)].concat());
    assert!(headings(&out).is_empty(), "{out:?}");
}

#[test]
fn title_size_counts_letters_of_replaced_text() {
    let start = "/Span << /ActualText (2.3 Attribute ) >> BDC (2.3 Attribute ) Tj EMC";
    let title = format!("BT 50 740 Td /F2 10 Tf {start} /F2 8 Tf (draw:text-areas) Tj ET ");
    let out = export(&[title, body(50, 700, 6)].concat());
    assert_eq!(out.nodes[0], h(2, "2.3 Attribute draw:text-areas"));
}

/// `before MUST after` at `(50, y)` and what is in `between`, with the bold word drawn after it.
fn drawn_apart(y: u32, before: (&str, f64), after: &str, between: &str) -> [String; 2] {
    // `MUST` is 2833 wide.
    let line = format!(
        "BT /F1 10 Tf 50 {y} Td [({}) -2833 ({after})] TJ ET ",
        before.0
    );
    let word = format!("BT /F2 10 Tf {} {y} Td (MUST) Tj ET ", 50. + before.1);
    [line + between, word]
}

const RECIPIENT: (&str, f64) = ("a recipient ", 48.91);

#[test]
fn word_drawn_after_the_page_goes_back_into_its_sentence() {
    let rest = t(10, 50, 688, "process protocol elements of any length.");
    let want = "a recipient MUST be able to parse and process protocol elements of any length.";
    let c = drawn_apart(700, RECIPIENT, " be able to parse and", &rest).concat();
    assert_eq!(export(&c).nodes, [p(want)]);

    let [line, word] = drawn_apart(700, RECIPIENT, " be able to parse and", &rest);
    let kids = vec![Mc(0, 0), El("Span", "", vec![Mc(0, 1)])];
    let doc = common::tagged(&[&(m(0, &line) + &m(1, &word))], vec![El("P", "", kids)]);
    assert_eq!(common::export(&doc, 0).nodes, [p(want)]);
}

#[test]
fn word_drawn_after_the_page_goes_back_into_its_cell() {
    let c = [
        GRID,
        &drawn_apart(431, ("a ", 8.34), " b", &t(10, 50, 422, "and so on")).concat(),
        &t(10, 155, 425, "c"),
        &t(10, 55, 405, "d"),
        &t(10, 155, 405, "e"),
    ];
    let cells = vec![
        cell(0, 0, "a MUST b and so on"),
        cell(0, 1, "c"),
        cell(1, 0, "d"),
        cell(1, 1, "e"),
    ];
    assert_eq!(export(&c.concat()).nodes, [table(2, 2, cells)]);
}

/// A table with lines above and below its titles and at its end, the second row's middle cell empty.
fn open_table() -> String {
    let rule = |y| format!("50 {y} m 350 {y} l S ");
    let row = |y, texts: [&str; 3]| -> String {
        let cells = texts.iter().zip([55, 155, 255]);
        cells.map(|(s, x)| t(10, x, y, s)).collect()
    };
    [
        [440, 420, 370].map(rule).concat(),
        row(425, ["Name", "Size", "Rate"]),
        row(405, ["one", "125", "6.0"]),
        row(390, ["two", "", "3.0"]),
        row(375, ["three", "760", "2.5"]),
    ]
    .concat()
}

#[test]
fn table_with_horizontal_lines_only_replaces_its_text() {
    let c = [
        t(10, 50, 460, "Above"),
        open_table(),
        t(10, 50, 340, "Below"),
    ];
    let texts = [
        ["Name", "Size", "Rate"],
        ["one", "125", "6.0"],
        ["two", "", "3.0"],
        ["three", "760", "2.5"],
    ];
    let cells = texts.iter().enumerate();
    let cells = cells.flat_map(|(r, row)| (0..3).map(move |c| cell(r, c, row[c])));
    assert_eq!(
        export(&c.concat()).nodes,
        [p("Above"), table(4, 3, cells.collect()), p("Below")]
    );
}

#[test]
fn numbered_italic_line_is_a_heading() {
    let c = [
        ti(10, 50, 700, "4.1. Event selection"),
        body(50, 680, 3),
        ti(10, 50, 600, "4.1.2 Top control sample"),
        body(50, 580, 6),
    ]
    .concat();
    let out = export(&c);
    let want = [
        &h(2, "4.1. Event selection"),
        &h(3, "4.1.2 Top control sample"),
    ];
    assert_eq!(headings(&out), want);
}

#[test]
fn other_italic_lines_are_no_headings() {
    let upright_number = "BT /F1 10 Tf 50 700 Td (2.1. ) Tj /F3 10 Tf (Let x be a point) Tj ET ";
    for line in [
        ti(10, 50, 700, "Event selection"),
        ti(10, 50, 700, "1. Event selection"),
        ti(10, 50, 700, "A. Event selection"),
        ti(10, 50, 700, "A.1 Event selection"),
        ti(10, 50, 700, "4.1 28.3"),
        ti(10, 50, 700, "4.1 Event selection . . . . . . 12"),
        ti(8, 50, 700, "4.1 Event selection"),
        t(10, 50, 700, "4.1 Event selection"),
        upright_number.to_owned(),
    ] {
        let out = export(&[line.as_str(), &body(50, 660, 6)].concat());
        assert_eq!(headings(&out), Vec::<&Node>::new(), "{line}");
    }
}

#[test]
fn numbered_line_of_an_italic_text_is_no_heading() {
    let text = body(50, 680, 6).replace("/F1", "/F3");
    let out = export(&[ti(10, 50, 740, "4.1 Event selection"), text].concat());
    assert_eq!(headings(&out), Vec::<&Node>::new());
}

#[test]
fn italic_title_on_two_lines_is_one_heading() {
    let want = [&h(2, "2.6 Boltzmann Machines and Belief Networks")];
    for (x, y) in [(50, 688), (68, 685)] {
        let c = [
            ti(10, 50, 700, "2.6 Boltzmann Machines and"),
            ti(10, x, y, "Belief Networks"),
            body(50, 650, 6),
        ];
        assert_eq!(headings(&export(&c.concat())), want, "{x} {y}");
    }
}

#[test]
fn italic_title_does_not_take_other_text() {
    let title = || ti(10, 50, 700, "2.6 Boltzmann Machines and");
    let want = h(2, "2.6 Boltzmann Machines and");
    for next in [
        t(10, 50, 688, "Belief Networks"),
        tb(10, 50, 688, "Belief Networks"),
        tb(10, 68, 685, "Belief Networks"),
    ] {
        let out = export(&[title(), next.clone(), body(50, 650, 6)].concat());
        assert_eq!(headings(&out).first(), Some(&&want), "{next}");
    }
    for next in [
        ti(8, 50, 688, "Belief Networks"),
        ti(11, 50, 688, "Belief Networks"),
        ti(10, 50, 688, "1. Belief Networks"),
    ] {
        let out = export(&[title(), next.clone(), body(50, 650, 6)].concat());
        assert_eq!(headings(&out), [&want], "{next}");
    }
    let out = export(&[title(), ti(10, 50, 688, "2.6.1 Belief"), body(50, 650, 6)].concat());
    assert_eq!(headings(&out), [&want, &h(3, "2.6.1 Belief")]);
}

#[test]
fn numbered_italic_paragraph_stays() {
    let lines = [
        "2.1 Let x be a point",
        "of the space",
        "that is near",
        "to the edge",
    ];
    let text: String = (0..)
        .zip(lines)
        .map(|(i, s)| ti(10, 50, 700 - 12 * i, s))
        .collect();
    let out = export(&[text, body(50, 600, 6)].concat());
    assert_eq!(out.nodes[0], p(&lines.join(" ")));
}

#[test]
fn italic_list_item_does_not_take_the_next_text() {
    let c = [
        ti(10, 50, 700, "1. Boltzmann"),
        ti(10, 68, 685, "Belief Networks"),
        body(50, 650, 6),
    ];
    let out = export(&c.concat());
    let want = [p("1. Boltzmann"), p("Belief Networks")];
    assert_eq!(out.nodes[..2], want);
}

#[test]
fn bold_italic_title_goes_on_in_bold() {
    let first = t(10, 50, 700, "2.6 Boltzmann Machines and").replace("/F1", "/F4");
    let c = [first, tb(10, 50, 688, "Belief Networks"), body(50, 650, 6)];
    let want = h(2, "2.6 Boltzmann Machines and Belief Networks");
    assert_eq!(headings(&export(&c.concat())), [&want]);
}

#[test]
fn italic_text_shows_where_columns_start() {
    let left = [
        t(10, 50, 712, "Model A"),
        t(10, 180, 712, "27.3"),
        t(10, 50, 700, "Model B"),
        tb(10, 242, 700, "28.4"),
        ti(10, 50, 640, "An italic note"),
    ];
    let right = [
        tb(10, 300, 700, "Results"),
        ti(10, 300, 680, "Another italic note"),
        body(320, 640, 9),
    ];
    let out = export(&[left.concat(), right.concat()].concat());
    assert_eq!(headings(&out), [&h(1, "Results")], "{out:?}");
}

#[test]
fn italic_text_is_not_cut_at_a_number() {
    let first = "Theorem 3.4. Let X be a compact space and f the map given by Theorem";
    let last = "2.1 and assume that the space X is connected";
    let middle = "and that it is a map of all the points of the space as told in the";
    for (step, lines) in [
        (12, vec![first, last]),
        (20, vec![first, last]),
        (12, vec![first, middle, last]),
    ] {
        let text: String = (0..)
            .zip(&lines)
            .map(|(i, s)| ti(10, 50, 740 - step * i, s))
            .collect();
        let out = export(&[text, body(50, 600, 9)].concat());
        assert_eq!(out.nodes[0], p(&lines.join(" ")), "{step}");
    }
}

#[test]
fn italic_line_in_an_upright_sentence_is_no_heading() {
    let c = [
        t(10, 50, 700, "The parts of it are listed in the"),
        ti(10, 50, 688, "2.1 Software standard for the design"),
        t(10, 50, 676, "of systems, which is out of print"),
        body(50, 600, 9),
    ];
    assert_eq!(headings(&export(&c.concat())), Vec::<&Node>::new());
}

#[test]
fn italic_title_stays_below_the_one_of_its_section() {
    let c = [
        ti(10, 50, 700, "4. Results"),
        ti(10, 50, 688, "4.1. Event selection"),
        body(50, 650, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(2, "4.1. Event selection")]);
}

#[test]
fn widely_spaced_italic_title_is_one_heading() {
    let lines = [
        "4.1. The selection of the events that are used in the search for the",
        "background events",
    ];
    let c = [ti(10, 50, 740, lines[0]), ti(10, 50, 720, lines[1])].concat();
    let out = export(&[c, body(50, 600, 9)].concat());
    assert_eq!(headings(&out), [&h(2, &lines.join(" "))]);
}

#[test]
fn large_number_joins_its_italic_title() {
    let c = [
        t(14, 50, 700, "2.1"),
        ti(14, 100, 700, "Growth conditions"),
        body(50, 650, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(2, "2.1 Growth conditions")]);
}

#[test]
fn italic_title_is_no_column_title() {
    let c = [
        tb(10, 50, 700, "Results"),
        tb(10, 230, 700, "Methods"),
        ti(10, 410, 700, "2.1 Data"),
        body(50, 680, 9),
        body(230, 680, 9),
        body(410, 680, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out).len(), 3, "{out:?}");
}

#[test]
fn italic_title_tight_below_a_paragraph_is_a_heading() {
    let c = [
        body(50, 724, 3),
        ti(10, 50, 688, "4.1. Event selection"),
        "BT /F1 10 Tf 50 676 Td (Events are chosen by hand) Tj ET ".to_owned(),
        body(50, 600, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(2, "4.1. Event selection")]);
}

#[test]
fn large_italic_title_takes_its_next_line() {
    let c = [
        ti(14, 50, 700, "2.6 Boltzmann"),
        ti(14, 74, 679, "Machines"),
        body(50, 640, 9),
    ];
    let want = h(2, "2.6 Boltzmann Machines");
    assert_eq!(headings(&export(&c.concat())), [&want]);
}

#[test]
fn widely_spaced_italic_text_is_at_most_one_heading() {
    let line = "everywhere in the space that is told in the text and is near to the edge";
    let text: String = (0..6)
        .map(|i| match i {
            0 => ti(10, 50, 740, &format!("2.1 {line}")),
            _ => ti(10, 50, 740 - 20 * i, line),
        })
        .collect();
    let out = export(&[text, body(50, 580, 9), body(50, 400, 9)].concat());
    assert_eq!(headings(&out).len(), 1, "{out:?}");
}

#[test]
fn italic_line_after_a_hyphen_is_no_heading() {
    let c = [
        tb(10, 50, 700, "The rules of the inter-"),
        ti(10, 50, 688, "2.1 Selection of events"),
        body(50, 600, 9),
    ];
    let out = export(&c.concat());
    assert!(out.nodes.contains(&p("2.1 Selection of events")), "{out:?}");
}

#[test]
fn italic_title_does_not_take_a_block_too_long_for_it() {
    let line = "everywhere in the space that is told in the text and is near to the edge";
    let text: String = (0..3).map(|i| ti(10, 50, 681 - 12 * i, line)).collect();
    let title = format!("4.1 {line}");
    let out = export(&[ti(10, 50, 700, &title), text, body(50, 580, 20)].concat());
    assert_eq!(headings(&out), [&h(2, &title)], "{out:?}");
}

#[test]
fn italic_title_below_a_smaller_note_is_a_heading() {
    let c = [
        ti(9, 50, 700, "A note on the table above"),
        ti(10, 50, 688, "4.1. Event selection"),
        body(50, 600, 9),
    ];
    let out = export(&c.concat());
    assert_eq!(headings(&out), [&h(2, "4.1. Event selection")]);
}
