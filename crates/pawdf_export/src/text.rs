//! Text cleanup and line joining.

const SOFT_HYPHEN: char = '\u{ad}';

/// Collapses whitespace, and removes soft hyphens and control characters.
pub(crate) fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = true;
        } else if c != SOFT_HYPHEN && !c.is_control() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    out
}

/// Joins the lines of one block, undoing the hyphenation of words broken across lines.
pub(crate) fn join_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut soft = false;
    for line in lines {
        let text = clean(line);
        let Some(first) = text.chars().next() else {
            continue;
        };
        let mut end = out.chars().rev();
        let (last, before) = (end.next(), end.next());
        if let Some(last) = last {
            let hyphen = matches!(last, '-' | '\u{2010}')
                && before.is_some_and(char::is_alphabetic)
                && first.is_alphabetic();
            if hyphen && first.is_lowercase() {
                out.pop();
            } else if !(soft || hyphen || is_cjk(last) && is_cjk(first)) {
                out.push(' ');
            }
        }
        out.push_str(&text);
        soft = line.trim_end().ends_with(SOFT_HYPHEN);
    }
    out
}

/// Chinese and Japanese characters and punctuation, written without spaces between words. Not
/// Hangul: Korean uses spaces.
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3000}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_join() {
        let cases: [(&[&str], &str); 10] = [
            (&["one  two ", " three"], "one two three"),
            (&["exam-", "ple"], "example"),
            (&["exam\u{ad}", "ple"], "example"),
            (&["Self-", "Attention"], "Self-Attention"),
            (&["a -", "b"], "a - b"),
            (&["pages 3-", "5"], "pages 3- 5"),
            (&["日本", "語です。", "はい"], "日本語です。はい"),
            (&["日本", "PDF"], "日本 PDF"),
            (&["한국", "어"], "한국 어"),
            (&["a\u{0}b\u{ad}c", "", "d"], "abc d"),
        ];
        for (lines, want) in cases {
            assert_eq!(join_lines(lines.iter().copied()), want, "{lines:?}");
        }
    }
}
