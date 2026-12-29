//! The HTML writer.

use std::fmt::{self, Write};
use std::ops::Range;

use crate::tree::{Node, Table};

/// Writes the nodes as an HTML fragment, one block element per line.
///
/// An image becomes `<img data-index="1" data-bbox="x0 y0 x1 y1" alt="...">`, without
/// `data-index` when no image object draws it, for the caller to replace.
pub fn html(nodes: &[Node]) -> String {
    let mut out = String::new();
    for (i, n) in nodes.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // Writing to a `String` cannot fail.
        let _ = node(&mut out, n);
    }
    out
}

/// Writes the first half of a paragraph, [`PageExport::continues`](crate::PageExport::continues),
/// to put after the `<p>` of the HTML that starts with the rest of it.
pub fn html_start(text: &str) -> String {
    Escaped(text).to_string()
}

struct Escaped<'a>(&'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for c in self.0.chars() {
            match c {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '"' => f.write_str("&quot;")?,
                c => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

fn node(out: &mut String, n: &Node) -> fmt::Result {
    match n {
        Node::Heading { level, text } => write!(out, "<h{level}>{}</h{level}>", Escaped(text)),
        Node::Paragraph { text } => write!(out, "<p>{}</p>", Escaped(text)),
        Node::List { start, items } => {
            let tag = if start.is_some() { "ol" } else { "ul" };
            match start {
                Some(n) if *n != 1 => write!(out, "<ol start=\"{n}\">")?,
                _ => write!(out, "<{tag}>")?,
            }
            for item in items {
                out.push_str("<li>");
                for (i, n) in item.iter().enumerate() {
                    match n {
                        Node::Paragraph { text } if i == 0 => write!(out, "{}", Escaped(text))?,
                        n => node(out, n)?,
                    }
                }
                out.push_str("</li>");
            }
            write!(out, "</{tag}>")
        }
        Node::Table(t) => table(out, t),
        Node::Image { index, bbox, alt } => {
            out.push_str("<img");
            if let Some(i) = index {
                write!(out, " data-index=\"{i}\"")?;
            }
            write!(
                out,
                " data-bbox=\"{:.2} {:.2} {:.2} {:.2}\" alt=\"{}\">",
                bbox.x0,
                bbox.y0,
                bbox.x1,
                bbox.y1,
                Escaped(alt.as_deref().unwrap_or_default())
            )
        }
    }
}

fn table(out: &mut String, t: &Table) -> fmt::Result {
    out.push_str("<table>");
    let mut cells = t.cells.iter().peekable();
    // Cells spanning down from rows above: the row they end before, and their columns.
    let mut open: Vec<(usize, Range<usize>)> = Vec::new();
    for row in 0..t.rows {
        out.push_str("<tr>");
        open.retain(|(until, _)| *until > row);
        open.sort_by_key(|(_, cols)| cols.start);
        let above = open.len();
        let (mut at, mut next) = (0, 0);
        while let Some(c) = cells.next_if(|c| c.row <= row) {
            // A reader puts a cell in the next free column, so a missing cell needs a stand-in.
            while at < c.col {
                let span = open[..above].get(next).map(|(_, cols)| cols.clone());
                let free = span.as_ref().map_or(c.col, |s| s.start.min(c.col));
                if at < free {
                    fill(out, free - at)?;
                    at = free;
                }
                if let Some(s) = span.filter(|s| s.start <= at) {
                    at = at.max(s.end);
                    next += 1;
                }
            }
            let tag = if c.header { "th" } else { "td" };
            write!(out, "<{tag}")?;
            if c.row_span > 1 {
                write!(out, " rowspan=\"{}\"", c.row_span)?;
            }
            if c.col_span > 1 {
                write!(out, " colspan=\"{}\"", c.col_span)?;
            }
            write!(out, ">{}</{tag}>", Escaped(&c.text))?;
            let end = c.col.saturating_add(c.col_span);
            if c.row_span > 1 {
                open.push((row.saturating_add(c.row_span), c.col..end));
            }
            at = at.max(end);
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    Ok(())
}

fn fill(out: &mut String, cols: usize) -> fmt::Result {
    match cols {
        1 => write!(out, "<td></td>"),
        n => write!(out, "<td colspan=\"{n}\"></td>"),
    }
}
