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

/// Whether a list label is only a marker: `Some(true)` for a number, a letter or a roman numeral
/// that counts, `Some(false)` for a bullet, `None` when it is text of its own.
pub(crate) fn marker(label: &str) -> Option<bool> {
    let label = label.trim();
    let core = label.trim_matches(|c: char| !c.is_alphanumeric());
    let number = core.chars().all(|c| c.is_numeric() || c == '.');
    let single = core.chars().count() == 1;
    if core.is_empty() {
        Some(false)
    } else if number || single || is_roman(core) {
        // Word's round bullet is a bare `o`, and dingbat bullets map to bare letters.
        Some(number || core.len() < label.len())
    } else {
        None
    }
}

/// The text of a list item without the bullet written into it, which the list's own replaces.
pub(crate) fn without_bullet(text: &str) -> &str {
    let bullet = |c: char| {
        matches!(c,
            '-' | '*' | '\u{b7}' | '\u{2013}' | '\u{2014}' | '\u{2022}' | '\u{2023}' | '\u{2043}'
            | '\u{2219}' | '\u{25a0}'..='\u{25ff}' | '\u{2700}'..='\u{27bf}'
            // Where symbol fonts put their bullets.
            | '\u{f000}'..='\u{f0ff}')
    };
    let rest = text.strip_prefix(bullet).and_then(|r| r.strip_prefix(' '));
    rest.unwrap_or(text)
}

/// Whether `s` is only a page number: `12`, `- 12 -`, `Page 12`, `12 of 40`, `xii`.
pub(crate) fn is_page_number(s: &str) -> bool {
    let lower = s.to_lowercase();
    let core = lower.trim_matches(|c: char| !c.is_alphanumeric());
    let bare = ["page ", "p."].iter().find_map(|p| core.strip_prefix(p));
    let core = bare.unwrap_or(core);
    let (number, count) = match core.split_once(" of ").or_else(|| core.split_once('/')) {
        Some((number, count)) => (number, Some(count)),
        None => (core, None),
    };
    [Some(number), count].into_iter().flatten().all(|n| {
        let n = n.trim();
        !n.is_empty() && (n.chars().all(char::is_numeric) || is_roman(n))
    })
}

/// Whether `s` is a roman numeral below 400 as normally written, in one case.
pub(crate) fn is_roman(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if s.is_empty() || s != lower && s != s.to_ascii_uppercase() {
        return false;
    }
    let up_to_three = |s: &str, one: char| s.chars().take(3).take_while(|c| *c == one).count();
    let mut rest = &lower[up_to_three(&lower, 'c')..];
    for (one, five, ten) in [('x', 'l', 'c'), ('i', 'v', 'x')] {
        let pair = rest.strip_prefix(one);
        rest = match pair.and_then(|r| r.strip_prefix([five, ten])) {
            Some(r) => r,
            None => {
                let r = rest.strip_prefix(five).unwrap_or(rest);
                &r[up_to_three(r, one)..]
            }
        };
    }
    rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers() {
        for label in ["1.", "(12)", "2.3.1", "a)", "(iv)", "XII.", "①", "３"] {
            assert_eq!(marker(label), Some(true), "{label}");
        }
        for label in ["•", "-", "", " \u{f0b7} ", "o", "\u{fffd}"] {
            assert_eq!(marker(label), Some(false), "{label}");
        }
        for label in ["Article 5", "API", "civil", "第1条"] {
            assert_eq!(marker(label), None, "{label}");
        }
    }

    #[test]
    fn bullets() {
        for (text, want) in [
            ("\u{2022} one", "one"),
            ("\u{f0b7} one", "one"),
            ("- one", "one"),
            ("-3 degrees", "-3 degrees"),
            ("o gato", "o gato"),
            ("$ 5", "$ 5"),
            ("\u{2022}", "\u{2022}"),
        ] {
            assert_eq!(without_bullet(text), want, "{text}");
        }
    }

    #[test]
    fn page_numbers() {
        for s in [
            "12",
            "- 12 -",
            "– 3 –",
            "Page 12",
            "p. 4",
            "12 of 40",
            "12/40",
            "Page 3 of 9",
            "iv",
            "XII",
            "１２",
        ] {
            assert!(is_page_number(s), "{s}");
        }
        for s in [
            "",
            "Chapter 2",
            "12 apples",
            "civil",
            "iiii",
            "1.2",
            "-",
            "page",
            "of 4",
        ] {
            assert!(!is_page_number(s), "{s}");
        }
    }

    #[test]
    fn roman_numerals() {
        for s in ["i", "iv", "XII", "xcix", "ccclxxxviii"] {
            assert!(is_roman(s), "{s}");
        }
        for s in ["", "iiii", "vv", "ic", "xivi", "Iv", "mix", "civil"] {
            assert!(!is_roman(s), "{s}");
        }
    }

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
