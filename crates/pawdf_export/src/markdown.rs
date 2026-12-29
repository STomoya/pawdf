//! The Markdown writer.

use crate::html::html;
use crate::tree::{Node, Table};

/// Writes the nodes as GitHub-flavored Markdown, with a blank line between blocks.
///
/// A table with spans, or with header cells below its first row, is written as HTML. An image
/// becomes `![alt](pawdf:image/1)`, or `![alt](pawdf:figure)` when no image object draws it, for
/// the caller to replace.
pub fn markdown(nodes: &[Node]) -> String {
    let blocks: Vec<String> = nodes.iter().map(node).collect();
    blocks.join("\n\n")
}

/// Writes the first half of a paragraph, [`PageExport::continues`](crate::PageExport::continues),
/// to put before the Markdown that starts with the rest of it.
pub fn markdown_start(text: &str) -> String {
    // The rest can go on with a tag that this opens, even right after the `<`.
    let mut out = escape_tags(&format!("{text}a>"));
    out.truncate(out.len().saturating_sub(2));
    escape_start(out)
}

fn escape_start(text: String) -> String {
    match block_start(&text) {
        Some(at) => format!("{}\\{}", &text[..at], &text[at..]),
        None => text,
    }
}

fn node(n: &Node) -> String {
    match n {
        Node::Heading { level, text } => {
            format!("{} {}", "#".repeat(usize::from(*level)), escape_tags(text))
        }
        Node::Paragraph { text } => escape_start(escape_tags(text)),
        Node::List { start, items } => {
            let items: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(i, nodes)| {
                    let marker = match start {
                        Some(n) => format!("{}. ", n.saturating_add(i)),
                        None => "- ".to_owned(),
                    };
                    item(&marker, nodes)
                })
                .collect();
            items.join("\n")
        }
        Node::Table(t) => pipe_table(t).unwrap_or_else(|| html(std::slice::from_ref(n))),
        Node::Image { index, alt, .. } => {
            let alt = escape(alt.as_deref().unwrap_or_default(), &['\\', '[', ']', '<']);
            match index {
                Some(i) => format!("![{alt}](pawdf:image/{i})"),
                None => format!("![{alt}](pawdf:figure)"),
            }
        }
    }
}

fn item(marker: &str, nodes: &[Node]) -> String {
    let mut body = String::new();
    for (i, n) in nodes.iter().enumerate() {
        if i > 0 {
            body.push_str(match n {
                Node::List { .. } => "\n",
                _ => "\n\n",
            });
        }
        body.push_str(&node(n));
    }
    let indent = " ".repeat(marker.len());
    let mut out = marker.to_owned();
    for (i, line) in body.lines().enumerate() {
        if i > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&indent);
            }
        }
        out.push_str(line);
    }
    out
}

/// Where a backslash stops `text` from starting a heading, list, quote, rule or code block.
fn block_start(text: &str) -> Option<usize> {
    let run = |c: char| text.len() - text.trim_start_matches(c).len();
    let ends = |at: usize| text[at..].is_empty() || text[at..].starts_with(' ');
    let digits = run_of_digits(text);
    if digits > 0 {
        return (text[digits..].starts_with(['.', ')']) && ends(digits + 1)).then_some(digits);
    }
    let starts = match text.chars().next()? {
        '#' => run('#') <= 6 && ends(run('#')),
        c @ ('-' | '*') => ends(1) || run(c) >= 3 && run(c) == text.len(),
        '+' => ends(1),
        '>' => true,
        c @ ('`' | '~') => run(c) >= 3,
        _ => false,
    };
    starts.then_some(0)
}

fn run_of_digits(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

fn escape(text: &str, special: &[char]) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escapes each `<` that could open a tag or a comment, which would hide the text after it.
fn escape_tags(text: &str) -> String {
    let last = text.rfind('>').unwrap_or(0);
    let mut out = String::with_capacity(text.len());
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        let next = text[i + c.len_utf8()..].chars().next();
        let opens = c == '<'
            && next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?'))
            // At the start of a block, one that is never closed counts too.
            && (i == 0 || i < last);
        if opens && !escaped {
            out.push('\\');
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    out
}

/// `None` when a pipe table cannot express it, or would be mostly empty cells.
fn pipe_table(t: &Table) -> Option<String> {
    let headed = t.cells.iter().any(|c| c.header);
    let simple = t
        .cells
        .iter()
        .all(|c| c.row_span == 1 && c.col_span == 1 && !(c.header && c.row > 0));
    if !simple || t.rows.saturating_mul(t.cols) > 4 * t.cells.len().max(16) {
        return None;
    }
    let mut grid = vec![String::new(); t.rows * t.cols];
    for c in &t.cells {
        if c.row >= t.rows || c.col >= t.cols {
            return None;
        }
        *grid.get_mut(c.row * t.cols + c.col)? = escape_tags(&escape(&c.text, &['|']));
    }
    let rule = format!("|{}", "---|".repeat(t.cols));
    let mut lines = Vec::new();
    if !headed {
        lines.push(format!("|{}", "  |".repeat(t.cols)));
        lines.push(rule.clone());
    }
    for (i, row) in grid.chunks(t.cols.max(1)).enumerate() {
        lines.push(format!("| {} |", row.join(" | ")));
        if headed && i == 0 {
            lines.push(rule.clone());
        }
    }
    Some(lines.join("\n"))
}
