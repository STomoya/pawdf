#![no_main]

use libfuzzer_sys::fuzz_target;
use pawdf_layout::pdfminer::{Params, analyze};
use pawdf_layout::table::tagged;
use pawdf_reader::{Matrix, PageContent, Rect, Rotation, StructTree};

const LETTER: Rect = Rect {
    x0: 0.,
    y0: 0.,
    x1: 612.,
    y1: 792.,
};

// Input: a type byte (even: PageContent, odd: StructTree), then postcard bytes, as the
// Python binding decodes them when unpickling.
fuzz_target!(|data: &[u8]| {
    let Some((kind, payload)) = data.split_first() else {
        return;
    };
    if kind % 2 == 0 {
        if let Ok(c) = postcard::from_bytes::<PageContent>(payload)
            && c.validate(c.images.len(), c.fonts.len()).is_ok()
        {
            let _ = analyze(&c, LETTER, Rotation::R0, &Params::default());
        }
    } else if let Ok(t) = postcard::from_bytes::<StructTree>(payload) {
        let content = PageContent::default();
        let _ = tagged(
            &content,
            &t,
            0,
            LETTER,
            Rotation::R0,
            &Matrix::IDENTITY,
            None,
            &Params::default(),
        );
    }
});
