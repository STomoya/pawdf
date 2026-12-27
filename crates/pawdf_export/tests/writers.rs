use pawdf_export::{Cell, Node, Table, html};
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
