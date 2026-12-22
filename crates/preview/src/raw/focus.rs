use super::maker_note::VendorNote;
use super::{canon, nikon, sony};
use crate::Result;
use crate::tiff::Source;

// The box Nikon shows for a point without a size.
const UNKNOWN_AREA_SIZE_FRACTION: f32 = 0.05;
pub(super) const SENSOR_ASPECT: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusArea {
    pub center_x: f32,
    pub center_y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocusPoints {
    pub primary: Option<FocusArea>,
    pub others: Vec<FocusArea>,
}

impl FocusPoints {
    pub fn is_known(&self) -> bool {
        self.primary.is_some()
    }
}

pub(super) fn read_focus_points(
    source: &mut impl Source,
    vendor_note: Option<&VendorNote>,
    camera_model: Option<&str>,
    picture_size: Option<(u32, u32)>,
) -> Result<FocusPoints> {
    match vendor_note {
        Some(VendorNote::Nikon(note)) => nikon::read_focus_points(source, Some(note), picture_size),
        Some(VendorNote::Canon(note)) => canon::read_focus_points(source, note, camera_model),
        Some(VendorNote::Sony(note)) => sony::read_focus_points(source, note),
        Some(
            VendorNote::Olympus(_)
            | VendorNote::Pentax(_)
            | VendorNote::Panasonic(_)
            | VendorNote::Fujifilm(_),
        )
        | None => Ok(FocusPoints::default()),
    }
}

pub(super) fn area_in_image(
    (image_width, image_height): (f32, f32),
    (center_x, center_y): (f32, f32),
    (width, height): (f32, f32),
) -> Option<FocusArea> {
    let inside =
        (0.0..=image_width).contains(&center_x) && (0.0..=image_height).contains(&center_y);
    if image_width <= 0.0 || image_height <= 0.0 || !inside {
        return None;
    }
    let side = |size: f32, image: f32, unknown: f32| match size > 0.0 {
        true => (size / image).min(1.0),
        false => unknown,
    };
    Some(FocusArea {
        center_x: center_x / image_width,
        center_y: center_y / image_height,
        width: side(width, image_width, UNKNOWN_AREA_SIZE_FRACTION),
        height: side(
            height,
            image_height,
            UNKNOWN_AREA_SIZE_FRACTION * SENSOR_ASPECT,
        ),
    })
}
