use super::maker_note::VendorNote;
use super::{Directories, Preview, pixel_size, tag};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

// https://exiftool.org/TagNames/Canon.html#AspectInfo
const CANON_ASPECT_INFO: u16 = 0x009A;
// Between a camera's own RAW frame and preview the shapes differ by under 0.5 %.
const SAME_SHAPE_WITHIN: f64 = 0.01;

/// The part of the stored picture the camera framed, as fractions of it.
///
/// A DNG's is what it asks for, whether or not its preview still shows what lies outside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Framing {
    fn checked([left, top, right, bottom]: [f64; 4]) -> Option<Self> {
        let lies_inside = left >= 0.0 && top >= 0.0 && right <= 1.0 && bottom <= 1.0;
        let has_area = left < right && top < bottom;
        let is_the_whole_picture = left == 0.0 && top == 0.0 && right == 1.0 && bottom == 1.0;
        (lies_inside && has_area && !is_the_whole_picture).then_some(Self {
            left: left as f32,
            top: top as f32,
            right: right as f32,
            bottom: bottom as f32,
        })
    }
}

pub(super) fn read_framing(
    source: &mut impl Source,
    directories: &Directories,
    previews: &[Preview],
) -> Result<Option<Framing>> {
    if directories.main_ifd.entry(tag::DNG_VERSION).is_some() {
        return read_default_user_crop(source, directories);
    }
    read_canon_aspect_crop(source, directories, previews)
}

pub(super) fn may_be_framed(source: &mut impl Source, directories: &Directories) -> Result<bool> {
    if directories.main_ifd.entry(tag::DNG_VERSION).is_some() {
        return Ok(read_default_user_crop(source, directories)?.is_some());
    }
    Ok(read_canon_aspect_frame(source, directories)?.is_some())
}

fn read_default_user_crop(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<Framing>> {
    let tiff = directories.tiff;
    let Some(raw_ifd) = pixel_size::full_resolution_ifd(source, directories)? else {
        return Ok(None);
    };
    let edges = tiff.read_rationals(source, &raw_ifd, tag::DEFAULT_USER_CROP)?;
    Ok(match edges.as_deref() {
        // DNG Specification, "DefaultUserCrop": top, left, bottom, right.
        Some(&[top, left, bottom, right]) => Framing::checked([left, top, right, bottom]),
        _ => None,
    })
}

// A body set to 1:1, 4:3 or 16:9 keeps the raw and its preview whole and records the framing.
fn read_canon_aspect_crop(
    source: &mut impl Source,
    directories: &Directories,
    previews: &[Preview],
) -> Result<Option<Framing>> {
    let frame = read_canon_aspect_frame(source, directories)?;
    Ok(frame
        .filter(|frame| frame.has_the_shape_of_the_largest(previews))
        .map(|frame| frame.framing))
}

fn read_canon_aspect_frame(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<CentredFrame>> {
    let Some(VendorNote::Canon(note)) = &directories.vendor_note else {
        return Ok(None);
    };
    let Some(entry) = note.ifd.entry(CANON_ASPECT_INFO) else {
        return Ok(None);
    };
    let values = none_if_damaged(note.tiff.read_unsigned_values(source, entry))?;
    Ok(match values.as_deref() {
        Some(&[_ratio, width, height, left, top]) => CentredFrame::of((width, height), (left, top)),
        _ => None,
    })
}

// why: the sizes are in the raw's own pixels, which for a reduced-size raw are not the picture's,
// so the frame is what the framing is centred in
struct CentredFrame {
    framing: Framing,
    width_to_height: f64,
}

impl CentredFrame {
    fn of((width, height): (u32, u32), (left, top): (u32, u32)) -> Option<Self> {
        let frame_side =
            |length: u32, margin: u32| Some(f64::from(length.checked_add(margin.checked_mul(2)?)?));
        let (across, down) = (frame_side(width, left)?, frame_side(height, top)?);
        let (left, top) = (f64::from(left), f64::from(top));
        let framing = Framing::checked([
            left / across,
            top / down,
            (left + f64::from(width)) / across,
            (top + f64::from(height)) / down,
        ])?;
        Some(Self {
            framing,
            width_to_height: across / down,
        })
    }

    fn has_the_shape_of_the_largest(&self, previews: &[Preview]) -> bool {
        pixel_size::plausible(pixel_size::largest_jpeg_size(previews)).is_some_and(
            |(width, height)| {
                let shapes = f64::from(width) / f64::from(height) / self.width_to_height;
                (shapes - 1.0).abs() <= SAME_SHAPE_WITHIN
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PreviewFormat, PreviewKind};
    use super::*;

    #[test]
    fn a_preview_of_no_size_cannot_vouch_for_a_framing() {
        let sizeless = Preview {
            kind: PreviewKind::PreviewBox,
            format: PreviewFormat::Jpeg,
            file_offset: 0,
            byte_length: 0,
            width: 0,
            height: 0,
        };

        let framed = CentredFrame::of((4000, 4000), (1000, 0)).unwrap();

        assert!(!framed.has_the_shape_of_the_largest(&[sizeless]));
    }
}
