use pawdf_export::{Cell, Node, Table, html, markdown};
use pawdf_reader::Rect;

fn p(text: &str) -> Node {
    Node::Paragraph { text: text.into() }
}

fn h(level: u8, text: &str) -> Node {
    Node::Heading {
        level,
        text: text.into(),
    }
}

fn cell(row: usize, col: usize, text: &str) -> Cell {
    Cell {
        row,
        col,
        row_span: 1,
        col_span: 1,
        header: false,
        text: text.into(),
    }
}

fn table(rows: usize, cols: usize, cells: Vec<Cell>) -> Node {
    Node::Table(Table { rows, cols, cells })
}

#[test]
fn html_blocks_are_escaped_one_per_line() {
    let nodes = [
        h(2, "A & B"),
        p("1 < 2 > \"0\""),
        Node::Image {
            index: Some(1),
            bbox: Rect {
                x0: 1.,
                y0: 2.5,
                x1: 3.,
                y1: 4.126,
            },
            alt: Some("a \"b\"".into()),
        },
        Node::Image {
            index: None,
            bbox: Rect {
                x0: 0.,
                y0: 0.,
                x1: 1.,
                y1: 1.,
            },
            alt: None,
        },
    ];
    assert_eq!(
        html(&nodes),
        concat!(
            "<h2>A &amp; B</h2>\n<p>1 &lt; 2 &gt; &quot;0&quot;</p>\n",
            "<img data-index=\"1\" data-bbox=\"1.00 2.50 3.00 4.13\" alt=\"a &quot;b&quot;\">\n",
            "<img data-bbox=\"0.00 0.00 1.00 1.00\" alt=\"\">"
        )
    );
}

#[test]
fn html_nested_list() {
    let inner = Node::List {
        ordered: true,
        items: vec![vec![p("x")], vec![p("y")]],
    };
    let list = Node::List {
        ordered: false,
        items: vec![vec![p("a")], vec![p("b"), inner], vec![p("c"), p("d")]],
    };
    assert_eq!(
        html(&[list]),
        "<ul><li>a</li><li>b<ol><li>x</li><li>y</li></ol></li><li>c<p>d</p></li></ul>"
    );
}

#[test]
fn html_table_spans_headers_and_holes() {
    let t = table(
        3,
        3,
        vec![
            Cell {
                col_span: 2,
                header: true,
                ..cell(0, 0, "h")
            },
            Cell {
                row_span: 2,
                ..cell(0, 2, "tall")
            },
            cell(1, 1, "b"),
            cell(2, 0, "c"),
            cell(2, 2, "e"),
        ],
    );
    assert_eq!(
        html(&[t]),
        concat!(
            "<table><tr><th colspan=\"2\">h</th><td rowspan=\"2\">tall</td></tr>",
            "<tr><td></td><td>b</td></tr><tr><td>c</td><td></td><td>e</td></tr></table>"
        )
    );
}

#[test]
fn markdown_blocks() {
    let image = |index| Node::Image {
        index,
        bbox: Rect {
            x0: 0.,
            y0: 0.,
            x1: 1.,
            y1: 1.,
        },
        alt: Some("a [b]".into()),
    };
    assert_eq!(
        markdown(&[h(3, "T"), p("one"), image(Some(1)), image(None)]),
        "### T\n\none\n\n![a \\[b\\]](pawdf:image/1)\n\n![a \\[b\\]](pawdf:figure)"
    );
}

#[test]
fn markdown_escapes_only_what_would_start_a_block() {
    for (text, want) in [
        ("# a", "\\# a"),
        ("#a", "#a"),
        ("- a", "\\- a"),
        ("-5 C", "-5 C"),
        ("---", "\\---"),
        ("+ a", "\\+ a"),
        ("* a", "\\* a"),
        ("> a", "\\> a"),
        ("1. a", "1\\. a"),
        ("12) a", "12\\) a"),
        ("1.5 a", "1.5 a"),
        ("```", "\\```"),
        ("~~~", "\\~~~"),
    ] {
        assert_eq!(markdown(&[p(text)]), want);
    }
}

#[test]
fn markdown_nested_lists_indent_by_marker_width() {
    let ul = Node::List {
        ordered: false,
        items: vec![vec![p("x")]],
    };
    let ol = Node::List {
        ordered: true,
        items: vec![vec![p("a"), ul], vec![p("b"), p("c")]],
    };
    assert_eq!(markdown(&[ol]), "1. a\n   - x\n2. b\n\n   c");
}

#[test]
fn markdown_tables() {
    let head = |c: Cell| Cell { header: true, ..c };
    let with_head = table(
        2,
        2,
        vec![
            head(cell(0, 0, "a|b")),
            head(cell(0, 1, "c")),
            cell(1, 0, "1"),
        ],
    );
    assert_eq!(markdown(&[with_head]), "| a\\|b | c |\n|---|---|\n| 1 |  |");
    let no_head = table(1, 2, vec![cell(0, 0, "a"), cell(0, 1, "b")]);
    assert_eq!(markdown(&[no_head]), "|  |  |\n|---|---|\n| a | b |");
    let row_head = table(
        2,
        2,
        vec![
            head(cell(0, 0, "a")),
            cell(0, 1, "b"),
            head(cell(1, 0, "c")),
            cell(1, 1, "d"),
        ],
    );
    let spanned = table(
        1,
        2,
        vec![Cell {
            col_span: 2,
            ..cell(0, 0, "a")
        }],
    );
    for t in [row_head, spanned] {
        assert_eq!(markdown(std::slice::from_ref(&t)), html(&[t]));
    }
}

#[test]
fn sparse_or_huge_tables_stay_small() {
    let max = u32::MAX as usize;
    let wide = table(
        1,
        max,
        vec![Cell {
            col_span: max,
            ..cell(0, 0, "a")
        }],
    );
    let mut cells: Vec<Cell> = (0..3000).map(|c| cell(0, c, "a")).collect();
    cells.extend((1..3000).map(|r| cell(r, 0, "b")));
    for t in [wide, table(3000, 3000, cells)] {
        assert!(markdown(std::slice::from_ref(&t)).len() < 1 << 20);
        assert!(html(&[t]).len() < 1 << 20);
    }
}
