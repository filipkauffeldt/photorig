use std::fmt;

use serde::{Deserialize, Serialize};

use crate::crop_frame::{Frame, Picture};

pub(crate) const SAME_RATIO_WITHIN: f32 = 0.005;

const THOUSANDTHS: f64 = 1000.0;
const LARGEST_TYPED_SIDE: f64 = 100_000.0;
const LONGEST_TYPED_RATIO: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CustomRatio {
    width: u32,
    height: u32,
}

impl CustomRatio {
    pub(crate) fn parse(typed: &str) -> Option<Self> {
        let side = |text: &str| {
            let length: f64 = text.trim().replace(',', ".").parse().ok()?;
            let thousandths = (length * THOUSANDTHS).round();
            (1.0..=LARGEST_TYPED_SIDE * THOUSANDTHS)
                .contains(&thousandths)
                .then_some(thousandths as u32)
        };
        let (width, height) = typed
            .split_once([':', 'x', 'X', '×', '/'])
            .unwrap_or((typed, "1"));
        let ratio = Self {
            width: side(width)?,
            height: side(height)?,
        };
        let (width, height) = (u64::from(ratio.width), u64::from(ratio.height));
        let is_too_narrow =
            width.max(height) > width.min(height).saturating_mul(LONGEST_TYPED_RATIO);
        (!is_too_narrow).then_some(ratio)
    }

    pub(crate) fn is_as_wide_as(self, other: CustomRatio) -> bool {
        u64::from(self.width) * u64::from(other.height)
            == u64::from(other.width) * u64::from(self.height)
    }

    pub(crate) fn is_upright(self) -> bool {
        self.height > self.width
    }

    pub(crate) fn turned(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }

    fn width_to_height(self) -> f32 {
        self.width as f32 / self.height as f32
    }

    pub(crate) fn named_shape(self) -> Option<CropShape> {
        let long = self.width.max(self.height);
        let short = self.width.min(self.height);
        CropShape::NAMED.into_iter().find(|shape| {
            shape.sides().is_some_and(|(wide, high)| {
                u64::from(long) * u64::from(high) == u64::from(short) * u64::from(wide)
            })
        })
    }
}

impl fmt::Display for CustomRatio {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let side = |thousandths: u32| f64::from(thousandths) / THOUSANDTHS;
        write!(formatter, "{}:{}", side(self.width), side(self.height))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub(crate) enum CropShape {
    #[default]
    Original,
    Free,
    ThreeByTwo,
    FourByThree,
    FiveByFour,
    Square,
    SixteenByNine,
    Custom(CustomRatio),
}

// An unknown word in a settings file means the default shape, not an unreadable file.
impl From<String> for CropShape {
    fn from(stored: String) -> Self {
        CropShape::NAMED
            .into_iter()
            .find(|shape| shape.label() == stored)
            .or_else(|| CustomRatio::parse(&stored).map(CropShape::Custom))
            .unwrap_or_default()
    }
}

impl From<CropShape> for String {
    fn from(shape: CropShape) -> Self {
        shape.label()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LastShape {
    pub(crate) shape: CropShape,
    pub(crate) swapped: bool,
}

impl CropShape {
    pub(crate) const NAMED: [CropShape; 7] = [
        CropShape::Original,
        CropShape::Free,
        CropShape::ThreeByTwo,
        CropShape::FourByThree,
        CropShape::FiveByFour,
        CropShape::Square,
        CropShape::SixteenByNine,
    ];

    pub(crate) fn label(self) -> String {
        match self {
            CropShape::Original => "Original".to_owned(),
            CropShape::Free => "Free".to_owned(),
            CropShape::Custom(ratio) => ratio.to_string(),
            named => named
                .sides()
                .map(|(long, short)| format!("{long}:{short}"))
                .unwrap_or_default(),
        }
    }

    fn sides(self) -> Option<(u32, u32)> {
        match self {
            CropShape::ThreeByTwo => Some((3, 2)),
            CropShape::FourByThree => Some((4, 3)),
            CropShape::FiveByFour => Some((5, 4)),
            CropShape::Square => Some((1, 1)),
            CropShape::SixteenByNine => Some((16, 9)),
            CropShape::Original | CropShape::Free | CropShape::Custom(_) => None,
        }
    }

    pub(crate) fn ratio(self, swapped: bool, picture: Picture) -> Option<f32> {
        let photo_is_upright = picture.height > picture.width;
        let (ratio, turned) = match self {
            CropShape::Free => return None,
            CropShape::Custom(ratio) => (ratio.width_to_height(), swapped),
            CropShape::Original => (
                picture.width.max(picture.height) / picture.width.min(picture.height),
                photo_is_upright != swapped,
            ),
            named => {
                let (long, short) = named.sides()?;
                (long as f32 / short as f32, photo_is_upright != swapped)
            }
        };
        Some(match turned {
            true => ratio.recip(),
            false => ratio,
        })
    }

    pub(crate) fn matching(
        frame: Frame,
        picture: Picture,
        saved: &[CustomRatio],
    ) -> (CropShape, bool) {
        let listed = CropShape::NAMED
            .into_iter()
            .chain(saved.iter().copied().map(CropShape::Custom));
        listed
            .flat_map(|shape| [false, true].map(|swapped| (shape, swapped)))
            .find(|&(shape, swapped)| {
                shape
                    .ratio(swapped, picture)
                    .is_some_and(|ratio| (frame.ratio() / ratio - 1.0).abs() < SAME_RATIO_WITHIN)
            })
            .unwrap_or((CropShape::Free, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(ratio: &str) -> CustomRatio {
        CustomRatio::parse(ratio).unwrap()
    }

    #[test]
    fn a_ratio_is_read_however_it_is_typed_and_nonsense_is_not() {
        for text in ["7:5", "7x5", "7×5", " 7 / 5 "] {
            assert_eq!(typed(text).to_string(), "7:5", "{text}");
        }
        assert_eq!(typed("2,35").to_string(), "2.35:1");
        assert_eq!(typed("4:5").to_string(), "4:5");
        assert_eq!(typed("1.91:1").to_string(), "1.91:1");
        for text in [
            "", "7:", ":5", "0:5", "-7:5", "7:5:3", "wide", "21:1", "inf", "1e9:1e9",
        ] {
            assert_eq!(CustomRatio::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_shape_is_stored_by_its_name_and_an_unknown_one_is_the_default() {
        let custom = CropShape::Custom(typed("7:5"));
        for shape in CropShape::NAMED.into_iter().chain([custom]) {
            assert_eq!(CropShape::from(shape.label()), shape);
        }
        assert_eq!(CropShape::from("golden".to_owned()), CropShape::Original);
    }
}
