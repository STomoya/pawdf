#![cfg(feature = "serde")]

mod common;

use common::{build_pdf, one_page, stream};
use pawdf_reader::{Document, PageContent};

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
