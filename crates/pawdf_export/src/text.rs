//! Text cleanup and line joining.

pub(crate) const SOFT_HYPHEN: char = '\u{ad}';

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
            } else if !(soft || hyphen || joins_cjk(last, first)) {
                out.push(' ');
            }
        }
        out.push_str(&text);
        soft = line.trim_end().ends_with(SOFT_HYPHEN);
    }
    out
}

/// Whether two characters meet inside Chinese or Japanese text.
pub(crate) fn joins_cjk(a: char, b: char) -> bool {
    let shared = |c: char| matches!(c, '\u{2014}' | '\u{2018}'..='\u{201d}' | '\u{2026}');
    is_cjk(a) && (is_cjk(b) || shared(b)) || shared(a) && is_cjk(b)
}

/// Chinese and Japanese characters and punctuation, written without spaces between words. Not
/// Hangul: Korean uses spaces.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c,
        // Fonts can map everyday characters to the radicals at the start of this range.
        '\u{2e80}'..='\u{312f}'
        | '\u{31a0}'..='\u{33ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

/// Whether a list label is only a bullet.
pub(crate) fn is_bullet(label: &str) -> bool {
    let label = label.trim();
    // Word's round bullet is a bare `o`.
    label == "o" || !label.contains(char::is_alphanumeric)
}

/// Whether one character labels all the items, as when a symbol font's bullet reads as a letter.
pub(crate) fn repeated_bullet(labels: &[Option<&str>]) -> bool {
    let mut labels = labels.iter().flatten().map(|l| l.trim());
    let first = labels.next().unwrap_or_default();
    let mut rest = labels.peekable();
    first.chars().count() == 1 && rest.peek().is_some() && rest.all(|l| l == first)
}

/// The number of a list's first item when the labels only count the items from there: a list
/// written with it needs no labels. An item can lack one, such as one continued from the page
/// before.
pub(crate) fn first_number(labels: &[Option<&str>]) -> Option<usize> {
    const AROUND: &[char] = &[
        '(', ')', '[', ']', '.', ':', ',', '（', '）', '．', '、', '。',
    ];
    let core = |l: &str| {
        l.trim_matches(|c: char| c.is_whitespace() || AROUND.contains(&c))
            .to_owned()
    };
    let given = || {
        labels
            .iter()
            .enumerate()
            .filter_map(|(i, l)| Some((i, (*l)?)))
    };
    let count = given().count();
    let bare = given().any(|(_, l)| core(l) == l.trim());
    let start = |value: fn(&str) -> Option<usize>| {
        let mut start = None;
        for (i, label) in given() {
            let first = value(&core(label))?.checked_sub(i)?;
            if first == 0 || start.is_some_and(|s| s != first) {
                return None;
            }
            start = Some(first);
        }
        start
    };
    if let Some(n) = start(decimal) {
        return Some(n);
    }
    // A lone `i)` is more likely to be the roman one.
    let roman_only =
        count == 1 && given().all(|(_, l)| is_roman(&core(l)) && !l.contains(['c', 'C', 'l', 'L']));
    let n = start(letter)
        .filter(|_| !roman_only)
        .or_else(|| start(roman))?;
    // Without punctuation it can be a term, such as a symbol or an abbreviation.
    (!bare || n == 1 && count > 1).then_some(n)
}

fn decimal(s: &str) -> Option<usize> {
    let mut chars = s.chars();
    if let (Some(c @ '\u{2460}'..='\u{2473}'), None) = (chars.next(), chars.next()) {
        return Some(c as usize - 0x245f);
    }
    let digit = |c: char| match c {
        '０'..='９' => Some(c as usize - '０' as usize),
        _ => c.to_digit(10).map(|d| d as usize),
    };
    // Markdown allows nine digits.
    if s.is_empty() || s.chars().count() > 9 {
        return None;
    }
    let value = s.chars().try_fold(0, |n, c| Some(n * 10 + digit(c)?))?;
    // A leading zero would be lost.
    (digit(s.chars().next()?) != Some(0)).then_some(value)
}

fn letter(s: &str) -> Option<usize> {
    match s.as_bytes() {
        [c] if c.is_ascii_alphabetic() => Some(usize::from(c.to_ascii_lowercase() - b'a') + 1),
        _ => None,
    }
}

fn roman(s: &str) -> Option<usize> {
    if !is_roman(s) {
        return None;
    }
    let (mut total, mut after) = (0, 0);
    for c in s.chars().rev() {
        let value = match c.to_ascii_lowercase() {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            'l' => 50,
            _ => 100,
        };
        match value < after {
            true => total -= value,
            false => total += value,
        }
        after = after.max(value);
    }
    Some(total)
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
    // In upper case, higher romans are more often abbreviations: `CV`, `CLI`.
    if s.contains(['C', 'L']) {
        return false;
    }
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
    fn numbers_of_labels() {
        for (labels, want) in [
            (&["1.", "2."][..], Some(1)),
            (&["(12)"], Some(12)),
            (&["1.\u{a0}", "\t2.\u{3000}"], Some(1)),
            (&["a)\u{a0}", "b)\u{a0}"], Some(1)),
            (&["i)\u{a0}"], Some(1)),
            (&["", "3.", "4."], Some(2)),
            (&["a)", "b)"], Some(1)),
            (&["c)"], Some(3)),
            (&["i)"], Some(1)),
            (&["i)", "ii)", "iii)", "iv)"], Some(1)),
            (&["h)", "i)", "j)"], Some(8)),
            (&["IX.", "X."], Some(9)),
            (&["I", "II"], Some(1)),
            (&["\u{2460}", "\u{2461}"], Some(1)),
            (&["３", "４"], Some(3)),
            (&["1.", "3."], None),
            (&["2.3.1"], None),
            (&["01"], None),
            (&["", "1."], None),
            (&["A"], None),
            (&["CV"], None),
            (&["m", "n"], None),
            (&["$5"], None),
            (&["第1条"], None),
            (&["99999999999999999999999"], None),
            (&["", ""], None),
            (&[], None),
        ] {
            let labels: Vec<_> = labels
                .iter()
                .map(|l| (!l.is_empty()).then_some(*l))
                .collect();
            assert_eq!(first_number(&labels), want, "{labels:?}");
        }
    }

    #[test]
    fn bullet_labels() {
        for (labels, want) in [
            (&["\u{2022}"][..], true),
            (&["-"], true),
            (&[" "], true),
            (&["\u{f0b7}"], true),
            (&["\u{fffd}"], true),
            (&["o"], true),
            (&["l", "l"], true),
            (&["l"], false),
            (&["V", "m"], false),
            (&["API", "API"], false),
        ] {
            let labels: Vec<_> = labels.iter().map(|l| Some(*l)).collect();
            let repeated = repeated_bullet(&labels);
            assert_eq!(
                repeated || is_bullet(labels[0].unwrap()),
                want,
                "{labels:?}"
            );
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
            "CV",
            "CLI",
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
        let cases: [(&[&str], &str); 12] = [
            (&["one  two ", " three"], "one two three"),
            (&["exam-", "ple"], "example"),
            (&["exam\u{ad}", "ple"], "example"),
            (&["Self-", "Attention"], "Self-Attention"),
            (&["a -", "b"], "a - b"),
            (&["pages 3-", "5"], "pages 3- 5"),
            (&["日本", "語です。", "はい"], "日本語です。はい"),
            (
                &["日本語の\u{2f47}", "本\u{2f08}文章"],
                "日本語の\u{2f47}本\u{2f08}文章",
            ),
            (&["そして\u{2026}", "はい"], "そして\u{2026}はい"),
            (&["日本", "PDF"], "日本 PDF"),
            (&["한국", "어"], "한국 어"),
            (&["a\u{0}b\u{ad}c", "", "d"], "abc d"),
        ];
        for (lines, want) in cases {
            assert_eq!(join_lines(lines.iter().copied()), want, "{lines:?}");
        }
    }
}
