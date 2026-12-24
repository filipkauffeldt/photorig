use rune::{El, el};

use crate::crop_geometry::FramedCrop;

// `whole` draws the picture as large as it is told to; the window keeps what the crop keeps.
pub(super) fn crop_window(
    framed: FramedCrop,
    key: String,
    whole: impl FnOnce([f32; 2]) -> El,
) -> El {
    let [left, top] = framed.picture_origin_in_frame();
    let [width, height] = framed.picture_size;
    let picture = whole(framed.picture_size)
        .key(format!("{key}-picture"))
        .absolute(left, top)
        .size(width, height)
        .rotate(-framed.clockwise_degrees.to_radians());
    el().key(key)
        .size(framed.frame.size[0], framed.frame.size[1])
        .clip_rounded(0.0)
        .child(picture)
}
