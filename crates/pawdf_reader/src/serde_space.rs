//! `Indexed`'s base travels as a space that cannot itself be `Indexed`, so decoding never
//! recurses. The reader never builds one over another (§8.6.6.3).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::model::{ColorSpace, ColorSpaceFamily};

#[derive(Serialize, Deserialize)]
enum Base {
    Gray,
    Rgb,
    Cmyk,
    Other {
        family: ColorSpaceFamily,
        components: u8,
    },
}

pub(crate) fn serialize<S: Serializer>(base: &ColorSpace, s: S) -> Result<S::Ok, S::Error> {
    let flat = match *base {
        ColorSpace::Gray => Base::Gray,
        ColorSpace::Rgb => Base::Rgb,
        ColorSpace::Cmyk => Base::Cmyk,
        ColorSpace::Other { family, components } => Base::Other { family, components },
        ColorSpace::Indexed { .. } => {
            return Err(serde::ser::Error::custom(
                "Indexed base of an Indexed space",
            ));
        }
    };
    flat.serialize(s)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Box<ColorSpace>, D::Error> {
    Ok(Box::new(match Base::deserialize(d)? {
        Base::Gray => ColorSpace::Gray,
        Base::Rgb => ColorSpace::Rgb,
        Base::Cmyk => ColorSpace::Cmyk,
        Base::Other { family, components } => ColorSpace::Other { family, components },
    }))
}
