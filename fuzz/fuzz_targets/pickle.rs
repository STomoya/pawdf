#![no_main]

use libfuzzer_sys::fuzz_target;
use pawdf_layout::pdfminer::{Params, analyze, analyze_regions};
use pawdf_layout::table::{BorderlessParams, RuledParams, borderless, ruled, tagged};
use pawdf_reader::{Matrix, PageContent, Rect, Rotation, StructTree};

// Input: a type byte, then postcard bytes shaped like what the Python binding decodes when
// unpickling a PageContent (page geometry and content) or a StructTree, which reach the layout
// functions together. Even: geometry and content. Odd: the same plus a structure tree.
fuzz_target!(|data: &[u8]| {
    let Some((kind, payload)) = data.split_first() else {
        return;
    };
    let p = Params::default();
    if kind % 2 == 0 {
        let Ok((media, rotate, display, c)) =
            postcard::from_bytes::<(Rect, Rotation, Matrix, PageContent)>(payload)
        else {
            return;
        };
        if c.validate(c.images.len(), c.fonts.len()).is_err() {
            return;
        }
        let _ = analyze(&c, media, rotate, &p);
        let _ = analyze_regions(&c, media, rotate, &display, &[media], &p);
        let _ = ruled(
            &c,
            media,
            rotate,
            &display,
            None,
            &RuledParams::default(),
            &p,
        );
        let _ = borderless(
            &c,
            media,
            rotate,
            &display,
            None,
            &BorderlessParams::default(),
            &p,
        );
    } else {
        let Ok((media, rotate, display, c, t)) =
            postcard::from_bytes::<(Rect, Rotation, Matrix, PageContent, StructTree)>(payload)
        else {
            return;
        };
        if c.validate(c.images.len(), c.fonts.len()).is_ok() {
            let _ = tagged(&c, &t, 0, media, rotate, &display, Some(media), &p);
        }
    }
});
