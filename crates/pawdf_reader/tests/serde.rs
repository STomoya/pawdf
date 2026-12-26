#![cfg(feature = "serde")]

mod common;

use common::{build_pdf, one_page, stream};
use std::sync::Arc;

use pawdf_reader::{
    ColorSpace, Diagnostic, DiagnosticKind, Document, Error, ErrorKind, Location, MarkedContentRef,
    ObjectRef, PageContent, Ref, StructElement, StructKid, StructTree,
};

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
    postcard::from_bytes(&postcard::to_allocvec(value).unwrap()).unwrap()
}

const FONT: &[u8] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

#[test]
fn page_content_round_trips() {
    let smask = stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
        b"\x80",
    );
    let image = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace [/Indexed /DeviceRGB 1 <ff000000ff00>] /BitsPerComponent 8 /SMask 7 0 R",
        b"\x00\x01",
    );
    let pdf = one_page(
        b"/P <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (Hi) Tj ET EMC \
          1 0 0 RG 0 0 m 10 10 l 5 5 10 10 20 20 c h S \
          q 10 0 0 10 0 0 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x01\x02\x03 EI Q \
          q 20 0 0 20 50 50 cm /Im1 Do Q",
        "<< /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >>",
        &[(5, FONT), (6, &image), (7, &smask)],
    );
    let content: PageContent = Document::from_bytes(pdf)
        .unwrap()
        .page(0)
        .unwrap()
        .content();
    assert!(!content.glyphs.is_empty() && !content.paths.is_empty());
    assert_eq!(content.images.len(), 2);
    assert!(!content.marked_contents.is_empty());
    assert_eq!(round_trip(&content), content);
}

#[test]
fn annotation_and_form_field_round_trip() {
    let objects: &[(u32, &[u8])] = &[
        (1, b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] >> >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R 6 0 R] >>"),
        (5, b"<< /Type /Annot /Subtype /Link /Rect [1 2 3 4] /Contents (c) /QuadPoints [1 2 3 2 3 4 1 4] /Dest [3 0 R /XYZ 10 20 0] >>"),
        (6, b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (value) /Rect [5 6 7 8] /P 3 0 R >>"),
    ];
    let doc = Document::from_bytes(build_pdf(objects, "/Root 1 0 R").0).unwrap();
    let annots = doc.page(0).unwrap().annotations();
    assert_eq!(annots.items.len(), 2);
    assert!(annots.items[0].dest.is_some());
    assert_eq!(round_trip(&annots.items), annots.items);
    let fields = doc.form_fields();
    assert_eq!(fields.items.len(), 1);
    assert_eq!(round_trip(&fields.items), fields.items);
}

fn element(children: Vec<StructKid>) -> StructElement {
    StructElement {
        role: "Div".into(),
        standard: "Div".into(),
        title: Some("t".into()),
        alt: None,
        actual_text: None,
        lang: Some("en".into()),
        expansion: None,
        page: Some(0),
        row_span: 2,
        col_span: 1,
        children,
    }
}

/// A tree whose single root starts a chain of `depth` nested elements.
fn chain(depth: usize) -> StructTree {
    let mut e = element(vec![StructKid::MarkedContent(MarkedContentRef {
        page: Some(0),
        mcid: 0,
        stream: None,
    })]);
    for _ in 1..depth {
        e = element(vec![StructKid::Element(Arc::new(e))]);
    }
    StructTree {
        roots: vec![Arc::new(e)],
        diagnostics: vec![],
    }
}

#[test]
fn struct_tree_round_trips() {
    let r = Ref {
        num: 9,
        generation: 0,
    };
    let leaf = element(vec![
        StructKid::MarkedContent(MarkedContentRef {
            page: Some(1),
            mcid: 3,
            stream: Some(r),
        }),
        StructKid::Object(ObjectRef {
            object: r,
            page: None,
            annotation: Some(2),
        }),
    ]);
    let tree = StructTree {
        roots: vec![
            Arc::new(element(vec![
                StructKid::Element(Arc::new(leaf.clone())),
                StructKid::Element(Arc::new(element(vec![]))),
            ])),
            Arc::new(leaf),
        ],
        diagnostics: vec![Diagnostic {
            kind: DiagnosticKind::BadStructTree,
            location: Location::Object(r),
        }],
    };
    assert_eq!(round_trip(&tree), tree);
}

#[test]
fn struct_tree_accepts_depth_64() {
    let tree = chain(64);
    assert_eq!(round_trip(&tree), tree);
}

#[test]
fn struct_tree_rejects_depth_65() {
    let bytes = postcard::to_allocvec(&chain(65)).unwrap();
    assert!(postcard::from_bytes::<StructTree>(&bytes).is_err());
}

fn glyph_content() -> PageContent {
    let pdf = one_page(
        b"/P <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (Hi) Tj ET EMC",
        "<< /Font << /F1 5 0 R >> >>",
        &[(5, FONT)],
    );
    Document::from_bytes(pdf)
        .unwrap()
        .page(0)
        .unwrap()
        .content()
}

fn invalid(c: &PageContent, images: usize, fonts: usize) -> bool {
    matches!(
        c.validate(images, fonts),
        Err(Error {
            kind: ErrorKind::InvalidContent { .. }
        })
    )
}

#[test]
fn validate_accepts_real_content() {
    let c = glyph_content();
    assert_eq!(c.validate(c.images.len(), c.fonts.len()), Ok(()));
}

#[test]
fn validate_rejects_bad_font_index() {
    let c = glyph_content();
    assert!(invalid(&c, 0, 0));
}

#[test]
fn validate_rejects_range_past_end() {
    let mut c = glyph_content();
    let n = c.glyphs.len();
    c.marked_contents[0].glyphs = 0..n + 1;
    assert!(invalid(&c, 0, 1));
    #[allow(clippy::reversed_empty_ranges)]
    {
        c.marked_contents[0].glyphs = 2..1;
    }
    assert!(invalid(&c, 0, 1));
    c.marked_contents[0].glyphs = 0..0;
    c.marked_contents[0].images = 0..1;
    assert!(invalid(&c, 0, 1));
    assert_eq!(c.validate(1, 1), Ok(()));
}

/// postcard bytes of `depth` nested `Indexed` spaces around `Gray`, each with hival 0 and an
/// empty lookup.
fn nested_indexed(depth: usize) -> Vec<u8> {
    let mut bytes = vec![3u8; depth];
    bytes.push(0);
    bytes.extend(std::iter::repeat_n([0u8, 0], depth).flatten());
    bytes
}

#[test]
fn indexed_over_indexed_cannot_be_encoded() {
    let inner = ColorSpace::Indexed {
        base: Box::new(ColorSpace::Gray),
        hival: 0,
        lookup: vec![0],
    };
    let outer = ColorSpace::Indexed {
        base: Box::new(inner),
        hival: 0,
        lookup: vec![0],
    };
    assert!(postcard::to_allocvec(&outer).is_err());
}

#[test]
fn deeply_nested_indexed_does_not_overflow() {
    assert_eq!(
        postcard::from_bytes::<ColorSpace>(&nested_indexed(1)).unwrap(),
        ColorSpace::Indexed {
            base: Box::new(ColorSpace::Gray),
            hival: 0,
            lookup: vec![]
        }
    );
    if let Ok(ColorSpace::Indexed { base, .. }) =
        postcard::from_bytes::<ColorSpace>(&nested_indexed(1_000_000))
    {
        assert!(!matches!(*base, ColorSpace::Indexed { .. }));
    }
}
