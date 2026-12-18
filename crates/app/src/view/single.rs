use rune::{Cursor, El, Pixels, Tx, col, el};

use super::crop::crop_outline;
use super::filmstrip::filmstrip;
use super::focus::focus_frames;
use super::marks::cover;
use super::picture::{PictureSources, turned_picture};
use super::resize_handle::resize_handle;
use crate::settings::PanelEdge;
use crate::state::{State, ZoomedDetail};
use crate::zoom_geometry::fitted_area;

pub(super) fn single_view(state: &State, zoomed: bool, display_scale: f32) -> El {
    col()
        .key("single")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(stage(state, zoomed, display_scale))
        .child(resize_handle(PanelEdge::Filmstrip))
        .child(filmstrip(state))
}

fn stage(state: &State, zoomed: bool, display_scale: f32) -> El {
    let picture =
        zoomed_picture(state, display_scale).unwrap_or_else(|| fitted_picture(state, !zoomed));
    let stage = el()
        .key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout(|state: &mut State, rect| state.window.resize_stage(rect[2], rect[3]))
        .on_wheel(State::wheel_over_stage)
        .on_magnify(State::magnify_stage)
        .on_double_press(State::double_click_stage)
        .on_smart_magnify(State::double_tap_stage)
        .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(state.browsing.cursor(), press, transaction);
        })
        .child(picture);
    match zoomed {
        true => stage
            .on_drag(State::drag_zoomed_picture)
            .cursor(pan_cursor(state)),
        false => stage,
    }
}

pub(super) fn pan_cursor(state: &State) -> Cursor {
    match state.browsing.zoom_is_grabbed() {
        true => Cursor::Grabbing,
        false => Cursor::Grab,
    }
}

fn zoomed_picture(state: &State, display_scale: f32) -> Option<El> {
    let picture = state.zoomed_picture(display_scale)?;
    let ([left, top], [width, height]) = (picture.origin, picture.size);
    let area = el()
        .key("zoomed-picture")
        .absolute(left, top)
        .size(width, height);
    let detail = picture
        .detail
        .map(|detail| detail_layer(state, state.browsing.cursor(), &detail, [width, height]));
    let layers = layered_picture(
        state,
        state.browsing.cursor(),
        &picture.texture,
        area,
        width,
        height,
    )
    .children(detail)
    .children(focus_frames(state, state.browsing.cursor(), width, height));
    Some(cover().key("zoom").clip_rounded(0.0).child(layers))
}

fn fitted_picture(state: &State, draggable_out: bool) -> El {
    let fitted = fitted_area(state.window.stage_size());
    let ([left, top], [width, height]) = (fitted.origin, fitted.size);
    let area = el().key("fitted").absolute(left, top).size(width, height);
    let outline = crop_outline(
        state.settings.general.show_crop,
        PictureSources::of(state),
        state.browsing.cursor(),
        width,
        height,
        "stage-crop".to_owned(),
    );
    let picture = photo_layers(state, state.browsing.cursor(), area, width, height)
        .children(outline)
        .children(focus_frames(state, state.browsing.cursor(), width, height))
        .on_double_press(State::double_click_fitted_picture);
    match draggable_out {
        true => {
            let index = state.browsing.cursor();
            picture.drag_out(move |state: &State| state.drag_out_of_photo(index))
        }
        false => picture,
    }
}

pub(super) fn photo_layers(state: &State, index: usize, area: El, width: f32, height: f32) -> El {
    match state.loupe.images.get(&index) {
        Some(image) => layered_picture(state, index, &image.textures.screen, area, width, height),
        None => area.children(thumbnail_underlay(state, index, width, height)),
    }
}

pub(super) fn layered_picture(
    state: &State,
    index: usize,
    texture: &Pixels,
    area: El,
    width: f32,
    height: f32,
) -> El {
    let picture =
        turned_picture(texture, state.photos.turns_of(index), width, height).key("picture");
    area.children(
        thumbnail_underlay(state, index, width, height)
            .into_iter()
            .chain([picture]),
    )
}

pub(super) fn detail_layer(
    state: &State,
    index: usize,
    detail: &ZoomedDetail,
    [width, height]: [f32; 2],
) -> El {
    let region = detail.shown;
    let (detail_width, detail_height) = (region.width() * width, region.height() * height);
    el().key(format!("detail{index}"))
        .absolute(region.left * width, region.top * height)
        .size(detail_width, detail_height)
        .child(turned_picture(
            &detail.texture,
            state.photos.turns_of(index),
            detail_width,
            detail_height,
        ))
}

fn thumbnail_underlay(state: &State, index: usize, width: f32, height: f32) -> Option<El> {
    let thumbnail = state.thumbnails.peek(index)?;
    Some(turned_picture(
        &thumbnail,
        state.photos.turns_of(index),
        width,
        height,
    ))
}
