#![cfg(feature = "serde")]

mod common;

use common::crypt::Enc;
use common::{CATALOG, PAGES, build_pdf};
use pawdf_core::{Diagnostic, DiagnosticKind, Encryption, File, Location, Ref};

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
    postcard::from_bytes(&postcard::to_allocvec(value).unwrap()).unwrap()
}

#[test]
fn encryption_round_trips() {
    let enc = Enc::new(4, "u", "o");
    let dict = enc.dict();
    let pdf = build_pdf(
        &[(1, CATALOG), (2, PAGES), (5, dict.as_bytes())],
        &format!("/Root 1 0 R {}", enc.trailer(5)),
    )
    .0;
    let e = File::from_bytes_with_password(pdf, "o")
        .unwrap()
        .encryption()
        .unwrap();
    assert_eq!(round_trip::<Encryption>(&e), e);
}

#[test]
fn diagnostics_round_trip() {
    let obj = Ref {
        num: 7,
        generation: 1,
    };
    let diags = vec![
        Diagnostic {
            kind: DiagnosticKind::BadFont,
            location: Location::Object(obj),
        },
        Diagnostic {
            kind: DiagnosticKind::BadImage,
            location: Location::Stream { obj, offset: 9 },
        },
        Diagnostic {
            kind: DiagnosticKind::BadOperands,
            location: Location::File(3),
        },
    ];
    assert_eq!(round_trip(&diags), diags);
}
