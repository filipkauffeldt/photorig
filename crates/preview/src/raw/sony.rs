use super::focus::{FocusArea, FocusPoints, area_in_image};
use super::maker_note::MakerNote;
use crate::Result;
use crate::tiff::{ByteOrder, Source, none_if_damaged};

// https://exiftool.org/TagNames/Sony.html
const FOCUS_LOCATION: u16 = 0x2027;
const FOCUS_FRAME_SIZE: u16 = 0x2037;
const FOCUS_MODE: u16 = 0x201B;
const MANUAL_FOCUS: u32 = 0;
// Width, height and a word that is zero when they mean nothing.
const FOCUS_FRAME_SIZE_BYTES: u64 = 6;

#[derive(Debug, Clone, Copy)]
enum FrameSize {
    Absent,
    MarkedMeaningless,
    Stated { width: f32, height: f32 },
}

pub(super) fn read_focus_points(source: &mut impl Source, note: &MakerNote) -> Result<FocusPoints> {
    let focus_mode = note
        .tiff
        .first_unsigned_value(source, &note.ifd, FOCUS_MODE)?;
    let location = match note.ifd.entry(FOCUS_LOCATION) {
        Some(entry) => none_if_damaged(note.tiff.read_unsigned_values(source, entry))?,
        None => None,
    };
    let frame =
        note.tiff
            .read_bytes(source, &note.ifd, FOCUS_FRAME_SIZE, FOCUS_FRAME_SIZE_BYTES)?;
    let frame_size = frame_size_of(frame.as_deref(), note.tiff.byte_order);
    Ok(FocusPoints {
        primary: location.and_then(|location| area_at_location(focus_mode, &location, frame_size)),
        others: Vec::new(),
    })
}

fn frame_size_of(bytes: Option<&[u8]>, byte_order: ByteOrder) -> FrameSize {
    let Some([width, height, validity]) = bytes.map(|bytes| bytes.as_chunks().0) else {
        return FrameSize::Absent;
    };
    let side = |pair: &[u8; 2]| f32::from(byte_order.u16(*pair));
    match byte_order.u16(*validity) {
        0 => FrameSize::MarkedMeaningless,
        _ => FrameSize::Stated {
            width: side(width),
            height: side(height),
        },
    }
}

fn area_at_location(
    focus_mode: Option<u32>,
    location: &[u32],
    frame_size: FrameSize,
) -> Option<FocusArea> {
    let &[image_width, image_height, x, y] = location else {
        return None;
    };
    if focus_mode == Some(MANUAL_FOCUS) {
        return None;
    }
    let is_in_the_middle = (x, y) == (image_width / 2, image_height / 2);
    let size = match frame_size {
        // A body with no point to report stores the middle and a meaningless size (ILCE-1M2).
        FrameSize::MarkedMeaningless if is_in_the_middle => return None,
        FrameSize::Absent | FrameSize::MarkedMeaningless => (0.0, 0.0),
        FrameSize::Stated { width, height } => (width, height),
    };
    area_in_image(
        (image_width as f32, image_height as f32),
        (x as f32, y as f32),
        size,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.001;

    fn frame(width: u16, height: u16, validity: u16) -> Vec<u8> {
        [width, height, validity]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn a_location_is_shown_unless_it_is_missing_outside_or_a_placeholder() {
        let valid = frame(60, 80, 0x0101);
        let invalid = frame(60, 80, 0);
        for (name, location, frame_bytes, expected) in [
            (
                "a stated frame",
                &[600, 400, 150, 100][..],
                Some(&valid[..]),
                Some([0.25, 0.25, 0.1, 0.2]),
            ),
            (
                "a stated frame in the middle",
                &[600, 400, 300, 200],
                Some(&valid),
                Some([0.5, 0.5, 0.1, 0.2]),
            ),
            (
                "no frame off the middle",
                &[600, 400, 150, 100],
                None,
                Some([0.25, 0.25, 0.05, 0.075]),
            ),
            (
                "a truncated frame",
                &[600, 400, 150, 100],
                Some(&valid[..5]),
                Some([0.25, 0.25, 0.05, 0.075]),
            ),
            (
                "no frame in the middle",
                &[600, 400, 300, 200],
                None,
                Some([0.5, 0.5, 0.05, 0.075]),
            ),
            (
                "the middle with a meaningless frame",
                &[600, 400, 300, 200],
                Some(&invalid),
                None,
            ),
            ("a truncated location", &[600, 400, 150], Some(&valid), None),
            ("no image size", &[0, 0, 0, 0], Some(&valid), None),
            (
                "outside the picture",
                &[600, 400, 601, 100],
                Some(&valid),
                None,
            ),
        ] {
            let frame_size = frame_size_of(frame_bytes, ByteOrder::Little);

            let area = area_at_location(None, location, frame_size);

            let shown = area.map(|area| [area.center_x, area.center_y, area.width, area.height]);
            assert_eq!(shown.is_some(), expected.is_some(), "{name}");
            for (actual, expected) in shown.iter().flatten().zip(expected.iter().flatten()) {
                assert!((actual - expected).abs() < TOLERANCE, "{name}: {shown:?}");
            }
        }
    }

    #[test]
    fn manual_focus_hides_the_point_and_an_unstated_focus_mode_does_not() {
        for (focus_mode, is_shown) in [(Some(MANUAL_FOCUS), false), (Some(2), true), (None, true)] {
            let area = area_at_location(focus_mode, &[600, 400, 150, 100], FrameSize::Absent);

            assert_eq!(area.is_some(), is_shown, "{focus_mode:?}");
        }
    }
}
