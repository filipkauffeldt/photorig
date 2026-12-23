use std::time::Duration;

use rune::{El, el, icon, row, text};

use super::marks::cover;
use super::no_picture::{VIDEO, clock_text};
use super::picture::fitted_size;
use crate::state::PictureSources;
use crate::theme::{colors, size, space, type_};

pub(super) fn video_tile(
    pictures: PictureSources,
    index: usize,
    [frame_width, frame_height]: [f32; 2],
    display_scale: f32,
    key: String,
    picture_layers: impl FnOnce(El, [f32; 2]) -> El,
) -> El {
    let Some((own_width, own_height)) = pictures.loader.video_picture_size(index) else {
        return el();
    };
    let aspect = own_width as f32 / own_height.max(1) as f32;
    let (width, height) = fitted_size(aspect, frame_width, frame_height);
    let drawn_width = width.min(own_width as f32 / display_scale);
    let drawn_height = height.min(own_height as f32 / display_scale);
    let picture = picture_layers(
        el().size(drawn_width, drawn_height),
        [drawn_width, drawn_height],
    );
    let tile = el()
        .key(key.clone())
        .size(width, height)
        .radius(size::IMAGE_RADIUS)
        .center()
        .child(picture)
        .child(video_mark(pictures.loader.video_length(index), width, &key));
    let is_smaller_than_its_tile = drawn_width < width;
    cover().center().child(match is_smaller_than_its_tile {
        true => tile.fill(colors().raised),
        false => tile,
    })
}

fn video_mark(length: Option<Duration>, tile_width: f32, key: &str) -> El {
    let length = length.map(clock_text).filter(|length| {
        let (length_width, _) = rune::text::measure(length, &[], type_::SMALL, None);
        let mark_width = size::MEMO_MARK + length_width + 3.0 * space::XXS;
        tile_width >= mark_width + 2.0 * space::XXS
    });
    let label_key = format!("{key}-length");
    row()
        .key(format!("{key}-mark"))
        .pin(Some(space::XXS), None, None, Some(space::XXS))
        .px(space::XXS)
        .py(space::XXS)
        .gap(space::XXS)
        .center_y()
        .fill(colors().scrim)
        .radius(size::PLACEHOLDER_RADIUS)
        .child(icon(&VIDEO, size::MEMO_MARK).color(colors().text))
        .children(length.map(|length| {
            text(length)
                .key(label_key)
                .font(type_::SMALL)
                .color(colors().text)
        }))
}
