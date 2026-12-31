mod common;

use common::K::{El, Mc};
use common::{h, m, p, runs, t, tb, ti};
use pawdf_export::{Node, Options, PageExport, markdown, markdown_start};
use pawdf_reader::{DiagnosticKind, Document};

fn export(doc: &Document) -> Vec<PageExport> {
    pawdf_export::document(doc, &Options::default()).unwrap()
}

fn pages(contents: &[String]) -> Document {
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    common::doc(&contents, "", &[])
}

/// A page with a header, a body line and a footer.
fn page(header: &str, body: &str, footer: &str) -> String {
    [
        t(10, 50, 770, header),
        t(10, 50, 400, body),
        t(10, 50, 20, footer),
    ]
    .concat()
}

const BODIES: [&str; 4] = ["alpha", "beta", "gamma", "delta"];

fn report() -> Document {
    let page = |(i, b): (usize, &&str)| page("Annual Report", b, &format!("Report {}", i + 1));
    pages(&BODIES.iter().enumerate().map(page).collect::<Vec<_>>())
}

#[test]
fn running_header_and_numbers_are_removed() {
    let out = export(&report());
    assert_eq!(out.len(), 4);
    for (i, page) in out.iter().enumerate() {
        assert_eq!(page.nodes, [p(BODIES[i])]);
        let footer = format!("Report {}", i + 1);
        assert_eq!(page.removed, ["Annual Report".to_owned(), footer]);
    }
}

#[test]
fn alternating_headers_are_removed() {
    let side = |i: usize| ["Left", "Right"][i % 2];
    let contents: Vec<_> = (0..7)
        .map(|i| [t(10, 50, 770, side(i)), t(10, 50, 400, "body")].concat())
        .collect();
    for page in export(&pages(&contents)) {
        assert_eq!(page.nodes, [p("body")]);
    }
}

#[test]
fn two_pages_drop_only_page_numbers() {
    let out = export(&pages(&[
        page("Head", "alpha", "1"),
        page("Head", "beta", "2"),
    ]));
    assert_eq!(out[0].nodes, [p("Head"), p("alpha")]);
    assert_eq!(out[1].nodes, [p("Head"), p("beta")]);
    assert_eq!(
        (&out[0].removed[..], &out[1].removed[..]),
        (&["1".into()][..], &["2".into()][..])
    );
}

#[test]
fn repeated_body_text_is_kept() {
    let contents = vec![t(10, 50, 400, "same"); 5];
    for page in export(&pages(&contents)) {
        assert_eq!((page.nodes, page.removed), (vec![p("same")], vec![]));
    }
}

#[test]
fn one_page_functions_remove_nothing() {
    let out = common::export(&report(), 0);
    assert_eq!(out.nodes, [p("Annual Report"), p("alpha"), p("Report 1")]);
    assert!(out.removed.is_empty());
}

#[test]
fn heading_levels_are_shared_across_pages() {
    let with_body = |size, title| {
        [
            t(size, 50, 600, title),
            t(10, 50, 400, "a line of plain body text"),
        ]
        .concat()
    };
    let doc = pages(&[with_body(24, "Big"), with_body(18, "Small")]);
    let out = export(&doc);
    assert_eq!(out[0].nodes[0], h(1, "Big"));
    assert_eq!(out[1].nodes[0], h(2, "Small"));
    assert_eq!(common::export(&doc, 1).nodes[0], h(1, "Small"));
}

#[test]
fn tagged_pages_are_left_alone() {
    let content = m(0, &t(10, 50, 770, "Top line"));
    let kids = (0..4).map(|i| El("P", "", vec![Mc(i, 0)])).collect();
    for page in export(&common::tagged(&[content.as_str(); 4], kids)) {
        assert_eq!(page.nodes, [p("Top line")]);
    }
}

#[test]
fn tree_diagnostics_are_reported_once() {
    let content = m(0, &t(10, 50, 400, "text"));
    let kids = (0..2)
        .map(|i| El("P", "/ID 5 /A 7", vec![Mc(i, 0)]))
        .collect();
    let bad = |e: &PageExport| {
        let kind = |d: &&pawdf_reader::Diagnostic| d.kind == DiagnosticKind::BadStructTree;
        e.diagnostics.iter().filter(kind).count()
    };
    let doc = common::tagged(&[content.as_str(); 2], kids);
    let counts: Vec<_> = export(&doc).iter().map(bad).collect();
    assert!(counts[0] > 0);
    assert_eq!(counts[1], 0);
    assert_eq!(bad(&common::export(&doc, 1)), counts[0]);
}

#[test]
fn large_title_is_not_a_page_number() {
    for title in ["2024", "xi", "7"] {
        let c = [
            t(24, 50, 750, title),
            t(10, 50, 400, "some body text"),
            t(10, 50, 20, "1"),
        ];
        let out = export(&pages(&[c.concat()]));
        let title = format!("{title}\"");
        assert!(format!("{:?}", out[0].nodes[0]).contains(&title), "{out:?}");
        assert_eq!(out[0].removed, ["1"]);
    }
}

#[test]
fn bad_params_are_an_error_without_pages() {
    let mut options = Options::default();
    options.params.boxes_flow = Some(2.);
    let out = pawdf_export::document(&pages(&[]), &options);
    assert!(
        matches!(out, Err(pawdf_export::Error::Layout(_))),
        "{out:?}"
    );
}

#[test]
fn text_without_a_size_is_no_heading() {
    let line = |y: u32, s: &str| format!("BT /F1 0.1 Tf 50 {y} Td ({s}) Tj ET ");
    let c = [line(400, "tiny text"), line(20, "12")].concat();
    let out = export(&pages(&[c]));
    assert_eq!(out[0].nodes, [p("tiny text")]);
    assert_eq!(out[0].removed, ["12"]);
}

/// Pages with these lines, far apart, above enough body text to tell its size.
fn headed(contents: &[&[String]]) -> Document {
    let body: String = (0..6)
        .map(|i| t(10, 50, 200 - 12 * i, "a line of plain body text"))
        .collect();
    let page = |c: &&[String]| [c.concat(), body.clone()].concat();
    pages(&contents.iter().map(page).collect::<Vec<_>>())
}

fn levels(doc: &Document) -> Vec<(u8, String)> {
    let nodes = export(doc).into_iter().flat_map(|e| e.nodes);
    let level = |n| match n {
        Node::Heading { level, text } => Some((level, text)),
        _ => None,
    };
    nodes.filter_map(level).collect()
}

fn at(levels: &[(u8, &str)]) -> Vec<(u8, String)> {
    levels.iter().map(|(l, s)| (*l, s.to_string())).collect()
}

#[test]
fn levels_follow_section_numbers() {
    let first = [
        t(14, 50, 650, "1 Alpha"),
        tb(10, 50, 550, "1.1 Beta"),
        tb(10, 50, 450, "1.1.1 Gamma"),
        tb(10, 50, 350, "1.1.1.1.1.1.1 Delta"),
    ];
    let doc = headed(&[&first, &[t(30, 50, 600, "Chart label")]]);
    let want = [
        (1, "1 Alpha"),
        (2, "1.1 Beta"),
        (3, "1.1.1 Gamma"),
        (6, "1.1.1.1.1.1.1 Delta"),
        (1, "Chart label"),
    ];
    assert_eq!(levels(&doc), at(&want));
}

#[test]
fn unnumbered_headings_take_the_level_of_their_style() {
    let lines = [
        t(18, 50, 680, "1 Alpha"),
        t(14, 50, 620, "1.1 Beta"),
        t(14, 50, 560, "1.2 Gamma"),
        t(14, 50, 500, "2 Delta"),
        t(14, 50, 440, "Notes"),
        tb(12, 50, 380, "Smaller"),
        t(18, 50, 320, "References"),
        t(30, 50, 260, "Title"),
    ];
    let want = [
        (1, "1 Alpha"),
        (2, "1.1 Beta"),
        (2, "1.2 Gamma"),
        (1, "2 Delta"),
        (2, "Notes"),
        (3, "Smaller"),
        (1, "References"),
        (1, "Title"),
    ];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn a_style_numbered_at_two_depths_alike_takes_the_shallower() {
    let lines = [
        t(14, 50, 650, "1.1 Beta"),
        t(14, 50, 550, "2 Delta"),
        t(14, 50, 450, "Notes"),
    ];
    let want = [(2, "1.1 Beta"), (1, "2 Delta"), (1, "Notes")];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn unnumbered_headings_rank_by_size_then_bold() {
    let lines = [
        t(14, 50, 650, "Regular"),
        tb(14, 50, 550, "Bold"),
        t(18, 50, 450, "Large"),
        tb(10, 50, 350, "Small"),
    ];
    let want = [(3, "Regular"), (2, "Bold"), (1, "Large"), (4, "Small")];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn bold_running_headers_are_removed() {
    let c = [tb(10, 50, 750, "Annual Report"), tb(10, 50, 20, "iii")];
    let out = export(&headed(&[&c, &c, &c]));
    for page in out {
        assert_eq!(page.removed, ["Annual Report", "iii"]);
        assert_eq!(page.nodes.len(), 1, "{:?}", page.nodes);
    }
}

#[test]
fn bold_header_of_a_few_pages_is_no_heading() {
    let with = |found: [usize; 3], y| {
        let line = |i| match found.contains(&i) {
            true => vec![tb(10, 50, y, "Annex rules")],
            false => vec![],
        };
        let contents: Vec<Vec<String>> = (0..12).map(line).collect();
        levels(&headed(
            &contents.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        ))
    };
    assert_eq!(with([1, 3, 5], 750), []);
    // Titles that happen to open pages far apart, and titles further down.
    assert_eq!(with([1, 5, 9], 750).len(), 3);
    assert_eq!(with([1, 3, 6], 750).len(), 3);
    assert_eq!(with([1, 3, 5], 600).len(), 3);
}

#[test]
fn large_bold_titles_on_nearby_pages_keep_their_look() {
    let title = [tb(18, 50, 750, "Chart")];
    let other = [t(18, 50, 600, "Regular")];
    let pages: Vec<&[String]> = (0..12)
        .map(|i| if i < 3 { &title[..] } else { &other })
        .collect();
    let out = levels(&headed(&pages));
    assert_eq!(out[0], (1, "Chart".into()));
    assert_eq!(out[3], (2, "Regular".into()));
}

#[test]
fn header_that_is_no_heading_stays_in_the_text() {
    let header = [tb(10, 50, 750, "Annex rules")];
    let pages: Vec<&[String]> = (0..12)
        .map(|i| if i < 3 { &header[..] } else { &[] })
        .collect();
    let out = export(&headed(&pages));
    assert_eq!(out[0].nodes[0], p("Annex rules"));
}

#[test]
fn bold_headers_with_page_numbers_are_no_headings() {
    let chapter = |i: usize| {
        format!(
            "Chapter {}: {}",
            i / 4 + 1,
            ["Alpha", "Beta", "Gamma"][i / 4]
        )
    };
    let apart = |i: usize| match i % 2 {
        0 => vec![
            tb(10, 50, 770, &format!("{}", i + 10)),
            tb(10, 85, 770, ["Introduction", "Methods"][i / 6]),
        ],
        _ => vec![],
    };
    let before = |i| vec![tb(10, 50, 20, &format!("{} | {}", i + 10, chapter(i)))];
    let after = |i| vec![tb(10, 50, 770, &format!("{} - {}", chapter(i), i + 10))];
    let header: [&dyn Fn(usize) -> Vec<String>; 3] = [&apart, &before, &after];
    for of in header {
        let contents: Vec<Vec<String>> = (0..12).map(of).collect();
        let contents: Vec<&[String]> = contents.iter().map(Vec::as_slice).collect();
        assert_eq!(levels(&headed(&contents)), []);
    }
}

#[test]
fn chapter_titles_opening_nearby_pages_are_headings() {
    let titles: Vec<[String; 1]> = (1..4)
        .map(|n| [tb(10, 50, 770, &format!("{n} Part"))])
        .collect();
    let mut contents: Vec<&[String]> = vec![&[]; 12];
    for (i, title) in titles.iter().enumerate() {
        contents[2 * i] = title;
    }
    assert_eq!(levels(&headed(&contents)).len(), 3);
}

#[test]
fn lone_heading_on_a_page_joins_its_number() {
    let opening = [t(18, 50, 500, "1"), t(18, 90, 500, "Introduction")].concat();
    let text = [t(10, 50, 500, "a line of plain body text")].concat();
    let out = export(&pages(&[opening, text.repeat(3)]));
    assert_eq!(out[0].nodes, [h(1, "1 Introduction")]);
}

#[test]
fn unnumbered_bold_heading_is_not_below_a_regular_one_of_its_size() {
    let regular = [t(14, 50, 650, "1.1 Alpha"), tb(14, 50, 550, "Notes")];
    let want = [(2, "1.1 Alpha"), (1, "Notes")];
    assert_eq!(levels(&headed(&[&regular])), at(&want));
    let bold = [tb(14, 50, 650, "1.1 Alpha"), t(14, 50, 550, "Notes")];
    let want = [(2, "1.1 Alpha"), (3, "Notes")];
    assert_eq!(levels(&headed(&[&bold])), at(&want));
}

#[test]
fn large_bold_titles_side_by_side_keep_their_look() {
    let lines = [
        tb(18, 50, 650, "One"),
        tb(18, 250, 650, "Two"),
        tb(18, 450, 650, "Three"),
        t(18, 50, 550, "Regular"),
    ];
    let want = [(1, "One"), (1, "Two"), (1, "Three"), (2, "Regular")];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn numbers_without_a_scheme_do_not_set_levels() {
    let chapter = |s| t(18, 50, 650, s);
    let section = |s| t(14, 50, 550, s);
    let step = |y, s| tb(10, 50, y, s);
    let first = [
        chapter("Setup"),
        section("Paper"),
        step(450, "1. Open the lid"),
        step(350, "2. Add paper"),
    ];
    let steps = [
        (1, "Setup"),
        (2, "Paper"),
        (3, "1. Open the lid"),
        (3, "2. Add paper"),
    ];
    // One procedure, then one that starts again.
    let doc = headed(&[&first, &[chapter("Care")]]);
    assert_eq!(levels(&doc), at(&[&steps[..], &[(1, "Care")]].concat()));
    let doc = headed(&[&first, &[step(450, "1. Wipe it")]]);
    assert_eq!(
        levels(&doc),
        at(&[&steps[..], &[(3, "1. Wipe it")]].concat())
    );

    let doc = headed(&[&first[..3], &[]]);
    assert_eq!(levels(&doc), at(&steps[..3]));

    let radio = [
        chapter("Setup"),
        section("Radio"),
        step(450, "2.4 GHz band"),
    ];
    let want = [(1, "Setup"), (2, "Radio"), (3, "2.4 GHz band")];
    assert_eq!(levels(&headed(&[&radio, &[]])), at(&want));
    let again = [step(450, "2.4 GHz band")];
    let want = [&want[..], &want[2..]].concat();
    assert_eq!(levels(&headed(&[&radio, &again])), at(&want));

    let numbered = [chapter("1 Setup"), step(450, "1. Open the lid")];
    let want = [(1, "1 Setup"), (2, "1. Open the lid")];
    assert_eq!(levels(&headed(&[&numbered, &[]])), at(&want));
}

#[test]
fn rising_section_numbers_set_levels() {
    let first = [
        t(30, 50, 650, "Cover"),
        t(18, 50, 550, "Subtitle"),
        t(14, 50, 450, "1 Alpha"),
    ];
    let second = [t(14, 50, 650, "3 Beta"), t(14, 50, 450, "A. Gamma")];
    let want = [
        (1, "Cover"),
        (1, "Subtitle"),
        (1, "1 Alpha"),
        (1, "3 Beta"),
        (1, "A. Gamma"),
    ];
    assert_eq!(levels(&headed(&[&first, &second])), at(&want));
}

#[test]
fn steps_do_not_hide_the_section_numbers() {
    let first = [
        t(30, 50, 650, "Cover"),
        t(14, 50, 550, "3.1 Alpha"),
        tb(10, 50, 450, "1. Open the lid"),
    ];
    let second = [t(14, 50, 650, "3.2 Beta"), tb(10, 50, 450, "1. Shut it")];
    let out = levels(&headed(&[&first, &second]));
    let sections: Vec<_> = out.iter().filter(|(_, s)| s.starts_with('3')).collect();
    assert_eq!(
        sections,
        [&(2, "3.1 Alpha".into()), &(2, "3.2 Beta".into())]
    );
}

#[test]
fn one_page_trusts_its_only_section_number() {
    let lines = [t(14, 50, 650, "3.1 Alpha"), tb(10, 50, 450, "Notes")];
    let want = [(2, "3.1 Alpha"), (3, "Notes")];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

/// The document with these lines added to each page, and what is left of each page's own body.
fn with_body(lines: &[Vec<String>]) -> Vec<PageExport> {
    let page = |(i, l): (usize, &Vec<String>)| {
        [l.concat(), t(10, 50, 400, &format!("body of page {i}"))].concat()
    };
    export(&pages(
        &lines.iter().enumerate().map(page).collect::<Vec<_>>(),
    ))
}

fn assert_only_body(out: &[PageExport]) {
    for (i, page) in out.iter().enumerate() {
        assert_eq!(page.nodes, [p(&format!("body of page {i}"))]);
    }
}

#[test]
fn footers_further_in_are_removed() {
    let footer = |n: usize| {
        vec![
            t(10, 50, 95, &format!("Report {n}")),
            t(10, 300, 95, &n.to_string()),
        ]
    };
    let out = with_body(&(1..5).map(footer).collect::<Vec<_>>());
    assert_only_body(&out);
    assert_eq!(out[2].removed, ["Report 3", "3"]);
    for page in with_body(&(1..3).map(footer).collect::<Vec<_>>()) {
        assert_eq!((page.nodes.len(), page.removed.len()), (3, 0));
    }
}

const SECTIONS: [&str; 4] = ["Scope", "Terms", "Syntax", "Fonts"];

#[test]
fn headers_that_change_by_section_are_removed() {
    // The first page of a section has none.
    let header = |i: usize| match i % 4 {
        0 => vec![],
        _ => vec![tb(
            10,
            50,
            770,
            &format!("{} Section {}", i / 4 + 1, SECTIONS[i / 4]),
        )],
    };
    let out = with_body(&(0..12).map(header).collect::<Vec<_>>());
    assert_only_body(&out);
    assert_eq!(out[5].removed, ["2 Section Terms"]);
}

#[test]
fn footers_differ_a_little_in_height() {
    let footer = |i: usize| vec![t(10, 50, [20, 27, 27, 27][i % 4], SECTIONS[i / 4])];
    assert_only_body(&with_body(&(0..12).map(footer).collect::<Vec<_>>()));
}

#[test]
fn header_of_a_single_page_is_kept() {
    let header = |i: usize| {
        vec![t(
            10,
            50,
            770,
            if matches!(i, 0 | 11) {
                "Notes"
            } else {
                "Scope"
            },
        )]
    };
    let out = with_body(&(0..12).map(header).collect::<Vec<_>>());
    assert_eq!(out[0].nodes, [p("Notes"), p("body of page 0")]);
    assert_eq!(out[5].nodes, [p("body of page 5")]);
    assert_eq!(out[11].nodes, [p("Notes"), p("body of page 11")]);
}

#[test]
fn table_headings_at_different_heights_are_kept() {
    let heading = |i: usize| vec![t(10, 50, 770 - 20 * (i as u32 / 3), SECTIONS[i / 3])];
    for page in with_body(&(0..12).map(heading).collect::<Vec<_>>()) {
        assert_eq!((page.nodes.len(), page.removed.len()), (2, 0));
    }
}

#[test]
fn large_titles_of_short_decks_are_kept() {
    for titles in [
        &["Alpha"; 3][..],
        &["Alpha", "Alpha", "Beta", "Beta"],
        &["Alpha", "Alpha", "Beta", "Beta", "Gamma", "Gamma"],
    ] {
        let slide = |(i, s): (usize, &&str)| [t(24, 50, 740, s), t(10, 50, 20, &i.to_string())];
        let slides: Vec<_> = titles.iter().enumerate().map(slide).collect();
        let doc = headed(&slides.iter().map(|s| &s[..]).collect::<Vec<_>>());
        let want: Vec<_> = titles.iter().map(|s| (1, *s)).collect();
        assert_eq!(levels(&doc), at(&want));
        for (i, page) in export(&doc).iter().enumerate() {
            assert_eq!(page.removed, [i.to_string()]);
        }
    }
}

#[test]
fn header_on_scattered_untagged_pages_is_removed() {
    const UNTAGGED: [usize; 4] = [0, 4, 8, 11];
    let header = |i| t(10, 50, 770, &format!("Annual Report, page {i}"));
    let body = t(10, 50, 400, "body");
    let content = |i| match UNTAGGED.contains(&i) {
        true => [header(i), body.clone()].concat(),
        false => m(0, &body),
    };
    let contents: Vec<String> = (0..12).map(content).collect();
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    let kids = (0..12).filter(|i| !UNTAGGED.contains(i));
    let kids = kids.map(|i| El("P", "", vec![Mc(i, 0)])).collect();
    for page in export(&common::tagged(&contents, kids)) {
        assert_eq!(page.nodes, [p("body")]);
    }
}

#[test]
fn lines_that_are_no_running_lines_are_kept() {
    let on = |found: &[usize], y: &dyn Fn(usize) -> u32, s: &str| {
        let lines = |i| match found.contains(&i) {
            true => vec![t(10, 50, y(i), s)],
            false => vec![],
        };
        let out = with_body(&(0..12).map(lines).collect::<Vec<_>>());
        for (i, page) in out.iter().enumerate() {
            let kept = usize::from(found.contains(&i));
            assert_eq!((page.nodes.len(), page.removed.len()), (1 + kept, 0), "{s}");
        }
    };
    let all: Vec<usize> = (0..12).collect();
    on(&[3, 4, 5], &|_| 700, "Multiply by");
    on(&[7], &|_| 770, "Preface");
    on(&all, &|i| 770 - 20 * (i as u32 % 4), "Moving");
    on(&all, &|_| 600, "Further in");
    on(&[5], &|_| 700, "42");
}

#[test]
fn bold_header_set_lower_on_one_page_is_no_heading() {
    let header = |i| [tb(10, 50, if i == 3 { 756 } else { 770 }, "Annual Report")];
    let contents: Vec<_> = (0..8).map(header).collect();
    let contents: Vec<&[String]> = contents.iter().map(|c| &c[..]).collect();
    assert_eq!(levels(&headed(&contents)), []);
}

#[test]
fn header_set_against_the_text_does_not_take_it_along() {
    let page = |s: &&str| {
        let body = format!("the first line under it is about {s}");
        [t(10, 50, 770, "Annual Report"), t(10, 50, 758, &body)].concat()
    };
    let out = export(&pages(&SECTIONS.iter().map(page).collect::<Vec<_>>()));
    for (page, s) in out.iter().zip(SECTIONS) {
        assert!(format!("{:?}", page.nodes).contains(&format!("about {s}")));
    }
}

#[test]
fn running_lines_of_turned_pages_are_removed() {
    let turned = |x: u32, s: &str| format!("BT /F1 10 Tf 0 1 -1 0 {x} 50 Tm ({s}) Tj ET ");
    let page = |i: usize| [turned(30, SECTIONS[i / 3]), turned(300, "body")].concat();
    let contents: Vec<String> = (0..12).map(page).collect();
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    for page in export(&common::rotated(90, &contents, "", &[])) {
        assert_eq!(page.nodes, [p("body")]);
    }
}

#[test]
fn numbers_that_do_not_count_with_the_pages_are_kept() {
    let invoice = |i: u32| {
        vec![
            t(10, 50, 700, &format!("Invoice {}", 4711 + 37 * i)),
            t(10, 400, 100, &format!("Total {}.50", 100 + 13 * i)),
        ]
    };
    for page in with_body(&(0..3).map(invoice).collect::<Vec<_>>()) {
        assert_eq!((page.nodes.len(), page.removed.len()), (3, 0));
    }
}

#[test]
fn numbers_that_count_with_the_pages_are_removed() {
    // Of the pages in between, one has no footer.
    let footer = |i: usize| match i {
        2 => vec![],
        _ => vec![t(10, 50, 95, &format!("2024 edition, page {} of 6", i + 1))],
    };
    let out = with_body(&(0..6).map(footer).collect::<Vec<_>>());
    assert_only_body(&out);
    assert_eq!(out[3].removed, ["2024 edition, page 4 of 6"]);
}

#[test]
fn running_lines_of_wide_pages_among_tall_ones_are_removed() {
    let is_wide = |i: usize| (4..7).contains(&i);
    let page = |i: usize| {
        let top = if is_wide(i) { 600 } else { 800 };
        [
            t(10, 50, top - 40, "Annual Report"),
            t(10, 50, 300, "body"),
            t(10, 50, 40, "Draft"),
        ]
        .concat()
    };
    let contents: Vec<String> = (0..10).map(page).collect();
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    let size = |i| if is_wide(i) { (800, 600) } else { (600, 800) };
    for page in export(&common::sized(size, &contents)) {
        assert_eq!(page.nodes, [p("body")]);
    }
}

/// `count` lines of the whole width, going down from `y`.
fn wide_lines(size: u32, y: u32, count: u32) -> String {
    let line = "This line of text runs along most of the width of the page it is on";
    (0..count)
        .map(|i| t(size, 50, y - (size + 2) * i, line))
        .collect()
}

#[test]
fn labels_do_not_set_the_body_size() {
    // The wide lines have 3 × 52 characters in 10 pt and 2 × 52 in 8 pt, the title 5, each label 4.
    let with = |labels: u32| {
        let label = |i| t(6, 50 + 60 * (i % 9), 500 - 30 * (i / 9), "12.5");
        let c = [
            t(18, 50, 740, "Chart"),
            wide_lines(10, 700, 3),
            wide_lines(8, 600, 2),
            (0..labels).map(label).collect(),
        ];
        levels(&pages(&[c.concat()]))
    };
    assert_eq!(with(63), at(&[(1, "Chart")]));
    // Wide lines have less than half of the characters.
    assert_eq!(with(64).len(), 3);
}

#[test]
fn deck_with_short_bullets_keeps_its_titles() {
    let titles = [
        "Quarterly results of the year",
        "What our customers told us",
        "Plans for the coming months",
        "Questions and next meeting",
    ];
    let slide = |title: &&str| {
        let text = |i: u32| ["Sales up", "Costs stable"][i as usize % 2];
        let bullet = |i| t(16, 70, 600 - 60 * i, text(i));
        [t(28, 50, 700, title), (0..4).map(bullet).collect()].concat()
    };
    let want: Vec<_> = titles.iter().map(|s| (1, *s)).collect();
    let slides: Vec<String> = titles.iter().map(slide).collect();
    assert_eq!(levels(&pages(&slides)), at(&want));
}

#[test]
fn long_note_does_not_set_the_body_size() {
    let paragraph = |i: u32| {
        let y = 690 - 50 * i;
        [
            t(11, 50, y, "A short paragraph of ordinary text that"),
            t(11, 50, y - 13, "goes on for a second line here."),
        ]
        .concat()
    };
    let c = [
        t(18, 50, 740, "Notice to members"),
        (0..8).map(paragraph).collect(),
        wide_lines(7, 200, 5),
    ];
    assert_eq!(
        levels(&pages(&[c.concat()])),
        at(&[(1, "Notice to members")])
    );
}

#[test]
fn title_on_every_slide_is_not_the_body_size() {
    // The titles and the wide bullets have more than half of the characters, the bullets' size 65%.
    let wide = [
        "Revenue went up by five percent",
        "Most of them liked the new site",
        "Two new offices open in spring",
        "Please send them before Friday",
    ];
    let title = "Results of the quarter in short";
    let slide = |first: &&str| {
        [
            t(28, 50, 730, title),
            t(18, 70, 640, first),
            t(18, 70, 580, "Costs stable"),
            t(18, 70, 520, "Two new sites"),
            t(18, 70, 460, "Hiring slows"),
        ]
        .concat()
    };
    let slides: Vec<String> = wide.iter().map(slide).collect();
    assert_eq!(levels(&pages(&slides)), at(&[(1, title); 4]));
}

#[test]
fn note_does_not_outvote_short_fields() {
    let field = |i: u32| {
        let y = 680 - 30 * i;
        t(10, 50, y, "Item number") + &t(10, 400, y, "12.50")
    };
    let c = [
        t(20, 50, 740, "Invoice"),
        (0..9).map(field).collect(),
        t(10, 50, 380, "Thank you for ordering from our shop again"),
        t(10, 50, 340, "We hope to see you back in the new year"),
        wide_lines(8, 120, 2),
    ];
    assert_eq!(levels(&pages(&[c.concat()])), at(&[(1, "Invoice")]));
}

#[test]
fn stray_numbers_do_not_put_a_style_above_its_section() {
    let contents = [
        tb(10, 50, 700, "1 First steps"),
        tb(10, 50, 660, "2 Reference"),
        tb(10, 50, 620, "2.1.1.1.1 Details"),
    ];
    let release = |s| {
        [
            t(14, 50, 650, s),
            tb(10, 50, 550, "Bugfixes"),
            tb(10, 50, 450, "Improvements"),
        ]
    };
    let doc = headed(&[&contents, &release("2.1.1 March"), &release("2.1.2 April")]);
    let want = [
        (1, "1 First steps"),
        (1, "2 Reference"),
        (5, "2.1.1.1.1 Details"),
        (3, "2.1.1 March"),
        (4, "Bugfixes"),
        (4, "Improvements"),
        (3, "2.1.2 April"),
        (4, "Bugfixes"),
        (4, "Improvements"),
    ];
    assert_eq!(levels(&doc), at(&want));
}

#[test]
fn a_style_with_stray_numbers_does_not_count_for_smaller_ones() {
    let lines = [
        t(18, 50, 700, "2.1.1 March"),
        t(18, 50, 660, "2.1.2 April"),
        t(14, 50, 620, "1 Setup"),
        t(14, 50, 580, "Notes"),
        t(14, 50, 540, "Remarks"),
        tb(10, 50, 500, "1.1 Parts"),
        tb(10, 50, 460, "Bugfixes"),
        tb(10, 50, 420, "Improvements"),
    ];
    let want = [
        (3, "2.1.1 March"),
        (3, "2.1.2 April"),
        (1, "1 Setup"),
        (4, "Notes"),
        (4, "Remarks"),
        (2, "1.1 Parts"),
        (4, "Bugfixes"),
        (4, "Improvements"),
    ];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn chapters_set_smaller_than_sections_keep_their_level() {
    let lines = [
        t(14, 50, 700, "1 INTRODUCTION"),
        tb(14, 50, 640, "1.1 Aims"),
        t(14, 50, 580, "2 METHODS"),
        tb(14, 50, 520, "2.1 Data"),
        t(14, 50, 460, "REFERENCES"),
        tb(10, 50, 420, "1 First step"),
        tb(10, 50, 380, "Note"),
        tb(10, 50, 340, "Hint"),
    ];
    let want = [
        (1, "1 INTRODUCTION"),
        (2, "1.1 Aims"),
        (1, "2 METHODS"),
        (2, "2.1 Data"),
        (1, "REFERENCES"),
        (1, "1 First step"),
        (3, "Note"),
        (3, "Hint"),
    ];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn stray_number_in_large_type_does_not_push_the_others_down() {
    // Half of the sections' style has a number.
    let chapter = |title, section| {
        [
            t(18, 50, 700, title),
            t(14, 50, 640, section),
            t(14, 50, 580, "Summary"),
        ]
    };
    let doc = headed(&[
        &[t(30, 50, 700, "1.4.1 is out"), t(18, 50, 600, "Foreword")],
        &chapter("1 Setup", "1.1 Parts"),
        &chapter("2 Use", "2.1 Modes"),
    ]);
    let want = [
        (3, "1.4.1 is out"),
        (1, "Foreword"),
        (1, "1 Setup"),
        (2, "1.1 Parts"),
        (2, "Summary"),
        (1, "2 Use"),
        (2, "2.1 Modes"),
        (2, "Summary"),
    ];
    assert_eq!(levels(&doc), at(&want));
}

#[test]
fn few_numbers_count_when_as_deep_as_those_of_larger_styles() {
    let lines = [
        t(18, 50, 700, "1 Alpha"),
        t(14, 50, 650, "2 Beta"),
        t(14, 50, 600, "Notes"),
        t(14, 50, 550, "Remarks"),
        tb(10, 50, 500, "2.1.1 Gamma"),
        tb(10, 50, 450, "Input"),
        tb(10, 50, 400, "Output"),
        tb(10, 50, 350, "2.1.2 Delta"),
        tb(10, 50, 300, "Errors"),
    ];
    let want = [
        (1, "1 Alpha"),
        (1, "2 Beta"),
        (1, "Notes"),
        (1, "Remarks"),
        (3, "2.1.1 Gamma"),
        (3, "Input"),
        (3, "Output"),
        (3, "2.1.2 Delta"),
        (3, "Errors"),
    ];
    assert_eq!(levels(&headed(&[&lines])), at(&want));
}

#[test]
fn header_that_only_starts_in_large_type_is_dropped() {
    for bold in [false, true] {
        let page = |i: u32| {
            let header = [
                (14, bold, "Annual Report"),
                (8, bold, &*format!(" | Internal use only | {i}")),
            ];
            let line = |k: u32| t(10, 50, 600 - 12 * k, &format!("text {i} {k} that goes on"));
            runs(50, 770, &header) + &(0..8).map(line).collect::<String>()
        };
        let out = export(&pages(&(1..5).map(page).collect::<Vec<_>>()));
        for (i, page) in out.iter().enumerate() {
            let header = format!("Annual Report | Internal use only | {}", i + 1);
            assert_eq!(page.removed, [header], "{page:?}");
        }
    }
}

#[test]
fn bold_header_of_a_few_pages_that_starts_in_large_type_is_no_heading() {
    let header = [(14, true, "Report"), (8, true, " | Annex A, internal use")];
    let page = |i: u32| {
        let line = |k: u32| t(10, 50, 600 - 12 * k, &format!("text {i} {k} that goes on"));
        let header = match i {
            0..3 => runs(50, 770, &header),
            _ => String::new(),
        };
        header + &(0..8).map(line).collect::<String>()
    };
    let out = export(&pages(&(0..12).map(page).collect::<Vec<_>>()));
    for page in &out[..3] {
        assert_eq!(page.nodes[0], p("Report | Annex A, internal use"));
    }
}

#[test]
fn large_turned_stamp_on_each_page_is_dropped() {
    let page = |i: u32| {
        let line = |k: u32| t(10, 50, 600 - 12 * k, &format!("text {i} {k} that goes on"));
        let stamp = "BT /F1 18 Tf 0 1 -1 0 300 700 Tm (DRAFT) Tj ET ";
        stamp.to_owned() + &(0..8).map(line).collect::<String>()
    };
    let out = export(&pages(&(0..4).map(page).collect::<Vec<_>>()));
    for page in &out {
        assert_eq!(page.removed, ["DRAFT"], "{page:?}");
    }
}

fn paths(doc: &Document) -> Vec<Vec<(u8, String)>> {
    let path = |e: PageExport| e.path.iter().map(|(l, s)| (*l, s.to_string())).collect();
    export(doc).into_iter().map(path).collect()
}

#[test]
fn path_tells_the_headings_open_where_a_page_starts() {
    let doc = headed(&[
        &[t(14, 50, 650, "1 Alpha"), tb(10, 50, 550, "1.1 Beta")],
        &[],
        &[tb(10, 50, 650, "1.2 Gamma"), tb(10, 50, 550, "1.2.1 Delta")],
        &[t(14, 50, 650, "2 Epsilon")],
        &[tb(10, 50, 650, "2.1.1 Zeta")],
        &[],
    ]);
    let want: [&[(u8, &str)]; 6] = [
        &[],
        &[(1, "1 Alpha"), (2, "1.1 Beta")],
        &[(1, "1 Alpha"), (2, "1.1 Beta")],
        &[(1, "1 Alpha"), (2, "1.2 Gamma"), (3, "1.2.1 Delta")],
        &[(1, "2 Epsilon")],
        &[(1, "2 Epsilon"), (3, "2.1.1 Zeta")],
    ];
    assert_eq!(paths(&doc), want.map(at));
}

#[test]
fn path_of_a_single_page_is_empty() {
    let doc = headed(&[&[t(14, 50, 650, "1 Alpha")], &[]]);
    assert_eq!(paths(&doc)[1], at(&[(1, "1 Alpha")]));
    assert!(common::export(&doc, 1).path.is_empty());
}

#[test]
fn path_leaves_out_headings_inside_lists() {
    let contents = [
        [
            m(0, &t(18, 50, 700, "Title")),
            m(1, &t(10, 50, 650, "Step")),
        ]
        .concat(),
        m(0, &t(10, 50, 700, "text")),
    ];
    let step = El("LBody", "", vec![El("H2", "", vec![Mc(0, 1)])]);
    let roots = vec![
        El("H1", "", vec![Mc(0, 0)]),
        El("L", "", vec![El("LI", "", vec![step])]),
        El("P", "", vec![Mc(1, 0)]),
    ];
    let doc = common::tagged(&[&contents[0], &contents[1]], roots);
    let list = &export(&doc)[0].nodes[1];
    assert!(
        matches!(list, Node::List { items, .. } if items[0] == [h(2, "Step")]),
        "{list:?}"
    );
    assert_eq!(paths(&doc)[1], at(&[(1, "Title")]));
}

const LINE: &str = "this line of the text is as wide as its column and";
const REST: &str = "goes on up here. More of the text follows it.";

/// Three full lines, then `last`, from the middle of the page.
fn column(last: &str) -> String {
    let lines = [LINE, LINE, LINE, last].into_iter().zip(0..);
    lines.map(|(s, i)| t(10, 50, 500 - 12 * i, s)).collect()
}

/// What `text` shows, as `/ActualText`.
fn shown_as(text: &str, body: &str) -> String {
    let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
    format!("/Span << /ActualText <FEFF{hex}> >> BDC {body}EMC ")
}

fn continues(contents: &[String]) -> Vec<String> {
    let out = export(&pages(contents));
    out.into_iter().map(|e| e.continues).collect()
}

#[test]
fn page_tells_the_first_half_of_its_first_paragraph() {
    let half = format!("{LINE} {LINE} {LINE} {LINE} ");
    let rest = t(10, 50, 650, REST);
    assert_eq!(continues(&[column(LINE), rest.clone()]), ["", &half]);
    // The first page's own text stays as it is.
    let doc = pages(&[column(LINE), rest.clone()]);
    let out = export(&doc);
    assert_eq!(out[0].nodes, [p(half.trim_end())]);
    assert_eq!(out[1].nodes, [p(REST)]);
    assert_eq!(common::export(&doc, 1).continues, "");

    let larger = rest.replace("/F1 10 Tf", "/F1 10.4 Tf");
    assert_eq!(continues(&[column(LINE), larger]), ["", &half]);

    let note = t(
        7,
        50,
        150,
        "1 A note in small type, at the foot of the page.",
    );
    let picture = "q 200 0 0 100 50 250 cm /Im1 Do Q ";
    let below = [column(LINE), picture.to_owned(), note].concat();
    assert_eq!(continues(&[below, rest]), ["", &half]);
}

#[test]
fn halves_are_joined_as_lines_are() {
    let split = "this line of the text is as wide as its col deposi-";
    let out = continues(&[column(split), t(10, 50, 650, "tion goes on.")]);
    assert!(out[1].ends_with("its col deposi"), "{out:?}");

    let soft = shown_as("its col deposi\u{ad}", &t(10, 50, 464, LINE));
    let first = column("").replace(&t(10, 50, 464, ""), &soft);
    let out = continues(&[first, t(10, 50, 650, "tion goes on.")]);
    assert!(out[1].ends_with("its col deposi"), "{out:?}");

    let line = |y: u32, s: &str| shown_as(s, &t(10, 50, y, LINE));
    let first = [line(500, "機能を有効にするには"), line(488, "当該")].concat();
    let out = continues(&[first, line(650, "コンテンツの特性による。")]);
    assert_eq!(out[1], "機能を有効にするには当該");
}

#[test]
fn paragraph_over_three_pages_has_the_half_before() {
    let middle = column(LINE).replacen(LINE, "middle of the text is as wide as its column and", 1);
    let out = continues(&[column(LINE), middle, t(10, 50, 650, REST)]);
    assert!(out[1].starts_with("this line"), "{out:?}");
    assert!(out[2].starts_with("middle of"), "{out:?}");
}

#[test]
fn other_pages_do_not_go_on() {
    let rest = || t(10, 50, 650, REST);
    let picture = "q 200 0 0 100 50 680 cm /Im1 Do Q ".to_owned();
    for (why, first, second) in [
        ("full stop", column(&format!("{LINE}.")), rest()),
        ("closed", column(&format!("{LINE}.\\)")), rest()),
        ("note mark", column(&format!("{LINE}.12")), rest()),
        (
            "room left",
            column("this one is not so wide as it, and"),
            rest(),
        ),
        ("capital", column(LINE), t(10, 50, 650, "Goes on up here.")),
        ("digit", column(LINE), t(10, 50, 650, "12 goes on up here.")),
        (
            "heading after",
            column(LINE) + &tb(10, 50, 300, "2 Terms"),
            rest(),
        ),
        (
            "heading first",
            column(LINE),
            tb(10, 50, 700, "terms") + &rest(),
        ),
        ("picture first", column(LINE), picture + &rest()),
        (
            "small first",
            column(LINE),
            t(7, 50, 700, "a small line that is on top of the page") + &rest(),
        ),
        ("empty page", String::new(), rest()),
        ("then empty", column(LINE), String::new()),
    ] {
        assert_eq!(continues(&[first, second]), ["", ""], "{why}");
    }
}

/// Two tagged pages: full lines, `last` and `after` them on the first, `first` and more on the second.
fn tagged_halves(last: &str, after: (&'static str, &str), first: &str) -> Vec<String> {
    let contents = [
        m(0, &column(last)) + &m(1, after.1),
        m(0, &t(10, 50, 650, first)) + &m(1, &t(10, 50, 600, LINE)),
    ];
    let p = |page, id| El("P", "", vec![Mc(page, id)]);
    let after = match after.0 {
        "L" => El("L", "", vec![El("LI", "", vec![p(0, 1)])]),
        "Table" => {
            let cell = El("TD", "", vec![Mc(0, 1)]);
            El("Table", "", vec![El("TR", "", vec![cell])])
        }
        role => El(role, "", vec![Mc(0, 1)]),
    };
    let roots = vec![p(0, 0), after, p(1, 0), p(1, 1)];
    let doc = common::tagged(&[&contents[0], &contents[1]], roots);
    export(&doc).into_iter().map(|e| e.continues).collect()
}

#[test]
fn tagged_pages_tell_the_first_half_too() {
    let half = format!("{LINE} {LINE} {LINE} {LINE} ");
    let note = t(7, 50, 150, "1 A note in small type.");
    let below = t(10, 50, 300, "An item");
    assert_eq!(tagged_halves(LINE, ("Note", &note), REST), ["", &half]);
    assert_eq!(tagged_halves(LINE, ("L", &below), REST), ["", ""]);
    assert_eq!(tagged_halves(LINE, ("H1", &below), REST), ["", ""]);
    assert_eq!(tagged_halves(LINE, ("Note", &note), "xii"), ["", ""]);
    assert_eq!(tagged_halves(LINE, ("Note", &note), "Goes on."), ["", ""]);
    assert_eq!(tagged_halves(LINE, ("Table", &below), REST), ["", &half]);
    let short = "this one is not so wide as it, and";
    assert_eq!(tagged_halves(short, ("Note", &note), REST), ["", ""]);
}

#[test]
fn japanese_sentences_and_items_do_not_go_on() {
    let line = |y: u32, s: &str| shown_as(s, &t(10, 50, y, LINE));
    let out = |last: &str, first: &str| {
        let before = [line(500, "機能を有効にするには"), line(488, last)].concat();
        continues(&[before, line(650, first)]).pop().unwrap()
    };
    assert_ne!(out("当該", "設定が必要"), "");
    for mark in [
        "。", "．", "｡", "！", "？", "：", "；", "…", "。」", "。）", "。12",
    ] {
        assert_eq!(out(&format!("当該{mark}"), "設定が必要"), "", "{mark}");
    }
    assert_eq!(out("当該", "２．設定が必要"), "");
    for mark in ["!", "?", ":", ";"] {
        let ended = [column(&format!("{LINE}{mark}")), t(10, 50, 650, REST)];
        assert_eq!(continues(&ended), ["", ""], "{mark}");
    }
}

#[test]
fn running_lines_do_not_part_the_halves() {
    let page = |i: u32| {
        let body = t(10, 50, 650, REST) + &column(LINE);
        let number = t(10, 300, 20, &i.to_string());
        t(10, 50, 770, "Annual Report") + &body + &number
    };
    let out = continues(&(1..5).map(page).collect::<Vec<_>>());
    assert_eq!(out[0], "");
    for half in &out[1..] {
        assert!(half.ends_with(&format!("{LINE} ")), "{out:?}");
    }
}

#[test]
fn unknown_last_paragraph_ends_the_search() {
    let contents = [
        m(0, &column(LINE)) + &m(1, &t(10, 50, 300, "A last paragraph that is")),
        m(0, &t(10, 50, 650, REST)),
    ];
    let ended = El("Span", "/Pg 10 0 R /ActualText (ended.)", vec![]);
    let roots = vec![
        El("P", "", vec![Mc(0, 0)]),
        El("P", "", vec![Mc(0, 1), ended]),
        El("P", "", vec![Mc(1, 0)]),
    ];
    let doc = common::tagged(&[&contents[0], &contents[1]], roots);
    let out = export(&doc);
    assert_eq!(out[1].continues, "", "{out:?}");
}

#[test]
fn tag_broken_at_a_soft_hyphen_stays_escaped() {
    let line = |s: &str| shown_as(s, &t(10, 50, 500, LINE));
    let out = export(&pages(&[line("a tag <\u{ad}"), t(10, 50, 650, "script>x")]));
    let whole = markdown_start(&out[1].continues) + &markdown(&out[1].nodes);
    assert_eq!(whole, "a tag \\<script>x");
}

/// Full lines in type of `size`, going up the page from `x` on.
fn sideways(size: u32, x: u32, lines: u32) -> String {
    let line = |i| {
        format!(
            "BT /F1 1 Tf 0 {size} -{size} 0 {} 50 Tm ({LINE}) Tj ET ",
            x + 12 * i
        )
    };
    (0..lines).map(line).collect()
}

#[test]
fn turned_text_does_not_set_the_size_of_cut_paragraphs() {
    let rest = t(10, 50, 650, REST);
    let out = continues(&[column(LINE), rest, sideways(10, 100, 12)]);
    assert!(out[1].starts_with(LINE), "{out:?}");
}

#[test]
fn turned_note_does_not_go_on() {
    let first = [sideways(10, 100, 4), sideways(7, 400, 1)].concat();
    assert_eq!(continues(&[first, sideways(10, 100, 4)]), ["", ""]);
}

#[test]
fn italic_titles_do_not_set_the_level_of_bold_ones() {
    let page = [
        tb(10, 50, 740, "1. Introduction"),
        ti(10, 50, 660, "1.1 Aims"),
        ti(10, 50, 580, "1.2 Methods"),
        ti(10, 50, 500, "1.3 Data"),
        tb(10, 50, 420, "References"),
    ];
    let want = [
        (1, "1. Introduction"),
        (2, "1.1 Aims"),
        (2, "1.2 Methods"),
        (2, "1.3 Data"),
        (1, "References"),
    ];
    assert_eq!(levels(&headed(&[&page])), at(&want));
}

#[test]
fn large_italic_titles_share_a_level() {
    let page = [
        t(18, 50, 740, "1 Introduction"),
        ti(14, 50, 660, "1.1 Aims"),
        ti(14, 50, 580, "1.2 Methods"),
        ti(14, 50, 500, "Summary"),
    ];
    let want = [
        (1, "1 Introduction"),
        (2, "1.1 Aims"),
        (2, "1.2 Methods"),
        (2, "Summary"),
    ];
    assert_eq!(levels(&headed(&[&page])), at(&want));
}

/// A page of small text below these lines, in a document of larger text.
fn among_small_text(lines: [String; 2]) -> Document {
    let small: String = (0..12)
        .map(|i| t(8, 50, 500 - 10 * i, "a line of small text on this page"))
        .collect();
    let text: String = (0..40)
        .map(|i| t(10, 50, 740 - 12 * i, "a line of plain body text"))
        .collect();
    pages(&[lines.concat() + &small, text.clone(), text])
}

#[test]
fn italic_sentence_among_small_text_is_no_heading() {
    let doc = among_small_text([
        ti(
            10,
            50,
            700,
            "Theorem 3.4. Let f be the map given by Theorem",
        ),
        ti(10, 50, 688, "2.1 and assume that the space X is connected"),
    ]);
    assert_eq!(levels(&doc), at(&[]));
}

#[test]
fn italic_title_among_small_text_is_a_heading() {
    for before in [
        ti(10, 50, 700, "2. Results"),
        ti(11, 50, 700, "A note on the text"),
    ] {
        let doc = among_small_text([before, ti(10, 50, 688, "2.1 Event selection")]);
        let found = levels(&doc);
        assert!(
            found.iter().any(|(_, s)| s == "2.1 Event selection"),
            "{found:?}"
        );
    }
}

#[test]
fn widely_spaced_italic_sentence_among_small_text_is_no_heading() {
    let doc = among_small_text([
        ti(
            10,
            50,
            700,
            "Theorem 3.4. Let X be a space and f the map given by Theorem",
        ),
        ti(10, 50, 680, "2.1 and assume that the space X is connected"),
    ]);
    assert_eq!(levels(&doc), at(&[]));
}

#[test]
fn italic_title_below_a_wrapped_one_among_small_text_is_a_heading() {
    let doc = among_small_text([
        ti(10, 50, 700, "2.1 Event selection in the") + &ti(10, 50, 688, "central region"),
        ti(10, 50, 676, "2.1.1 Trigger requirements"),
    ]);
    let want = [
        (2, "2.1 Event selection in the central region"),
        (3, "2.1.1 Trigger requirements"),
    ];
    assert_eq!(levels(&doc), at(&want));
}
