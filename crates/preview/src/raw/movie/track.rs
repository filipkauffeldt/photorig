use photorig_core::Orientation;

use super::super::iso_boxes::{IsoBox, find, find_each, read_children};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

// ISO/IEC 14496-12, 8.3 and 8.4: a track, its header, and the handler that names its kind.
const TRACK_BOX: &str = "trak";
const TRACK_HEADER_BOX: &str = "tkhd";
const MEDIA_BOX: &str = "mdia";
const HANDLER_BOX: &str = "hdlr";
const HANDLER_KIND_POSITION: u64 = 8;
const VIDEO_HANDLER: u32 = u32::from_be_bytes(*b"vide");
// ISO/IEC 14496-12, 8.3.2: the track header ends in a matrix of nine 16.16 numbers, a b u c d v
// x y w, then the width and height.
const MATRIX_POSITION: u64 = 40;
const WIDE_MATRIX_POSITION: u64 = 52;
const WIDE_TRACK_HEADER_VERSION: u8 = 1;
const MATRIX_A: u64 = 0;
const MATRIX_B: u64 = 4;
const MATRIX_C: u64 = 12;
const MATRIX_D: u64 = 16;
const WIDTH_AFTER_MATRIX: u64 = 36;
const HEIGHT_AFTER_MATRIX: u64 = 40;
const FRACTION_BITS: u32 = 16;
const ONE: i32 = 1 << FRACTION_BITS;

pub(super) struct VideoTrack {
    pub(super) frame_size: Option<(u32, u32)>,
    pub(super) rotation: Orientation,
}

pub(super) fn read_video_track(
    source: &mut impl Source,
    movie: &[IsoBox],
) -> Result<Option<VideoTrack>> {
    for track in find_each(movie, TRACK_BOX) {
        let found = read_if_video(source, track);
        if let Some(video) = none_if_damaged(found)?.flatten() {
            return Ok(Some(video));
        }
    }
    Ok(None)
}

fn read_if_video(source: &mut impl Source, track: &IsoBox) -> Result<Option<VideoTrack>> {
    let boxes = read_children(source, track.body.clone())?;
    if !is_video(source, &boxes)? {
        return Ok(None);
    }
    let Some(header) = find(&boxes, TRACK_HEADER_BOX) else {
        return Ok(None);
    };
    let [version, ..] = header.read_u32(source, 0)?.to_be_bytes();
    let matrix = match version {
        WIDE_TRACK_HEADER_VERSION => WIDE_MATRIX_POSITION,
        _ => MATRIX_POSITION,
    };
    let mut turn = [0; 4];
    for (value, position) in turn
        .iter_mut()
        .zip([MATRIX_A, MATRIX_B, MATRIX_C, MATRIX_D])
    {
        *value = header.read_u32(source, matrix + position)?.cast_signed();
    }
    let width = header.read_u32(source, matrix + WIDTH_AFTER_MATRIX)? >> FRACTION_BITS;
    let height = header.read_u32(source, matrix + HEIGHT_AFTER_MATRIX)? >> FRACTION_BITS;
    Ok(Some(VideoTrack {
        frame_size: (width > 0 && height > 0).then_some((width, height)),
        rotation: rotation_of(turn),
    }))
}

fn is_video(source: &mut impl Source, track: &[IsoBox]) -> Result<bool> {
    let Some(media) = find(track, MEDIA_BOX) else {
        return Ok(false);
    };
    let media = read_children(source, media.body.clone())?;
    let Some(handler) = find(&media, HANDLER_BOX) else {
        return Ok(false);
    };
    Ok(handler.read_u32(source, HANDLER_KIND_POSITION)? == VIDEO_HANDLER)
}

// Cameras and phones turn a clip by quarters only; anything else is shown as stored.
fn rotation_of(matrix_turn: [i32; 4]) -> Orientation {
    match matrix_turn {
        [0, ONE, c, 0] if c == -ONE => Orientation::Rotate90,
        [a, 0, 0, d] if a == -ONE && d == -ONE => Orientation::Rotate180,
        [0, b, ONE, 0] if b == -ONE => Orientation::Rotate270,
        _ => Orientation::Normal,
    }
}
