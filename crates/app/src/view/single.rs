use rune::{Cursor, El, Pixels, Tx, col, el};

use super::crop::crop_window;
use super::crop_tool::{crop_bar, crop_stage};
use super::filmstrip::filmstrip;
use super::focus::focus_frames;
use super::marks::cover;
use super::no_picture;
use super::peaking::peaking_overlay;
use super::photo_name::photo_accessible_name;
use super::picture::turned_picture;
use super::resize_handle::resize_handle;
use super::video::video_tile;
use crate::crop_tool::CropTool;
use crate::loader::ThumbnailCache;
use crate::panels::PanelEdge;
use crate::state::{
    PictureSources, QuarterTurns, State, ZoomedDetail, ZoomedPicture, zoomed_detail_of,
};
use crate::zoom_geometry::{Area, fitted_area};

pub(super) fn single_view(state: &State, zoomed: bool, display_scale: f32) -> El {
    let photo = match state.crop_tool() {
        Some(tool) => cropping(state, tool),
        None => vec![stage(state, zoomed, display_scale)],
    };
    col()
        .key("single")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .children(photo)
        .child(resize_handle(PanelEdge::Filmstrip))
        .child(filmstrip(&state.browsing, &state.window.panels))
}

fn cropping(state: &State, tool: &CropTool) -> Vec<El> {
    let index = state.browsing.cursor();
    let stage_size = state.window.stage_size();
    let label = state
        .photos
        .record(index)
        .map(|record| photo_accessible_name(record, &state.uploads.marks, None, false));
    vec![
        crop_stage(tool, state.picture_sources(), index, stage_size, label),
        crop_bar(
            tool,
            &state.settings.general.crop.saved_ratios(),
            state.cropping.clipboard.holds_a_crop(),
            stage_size,
        ),
    ]
}

fn stage(state: &State, zoomed: bool, display_scale: f32) -> El {
    let pictures = state.picture_sources();
    let cursor = state.browsing.cursor();
    let show_focus_point = state.settings.general.show_focus_point;
    let picture = state
        .zoomed_picture(display_scale)
        .map(|picture| zoomed_picture(picture, pictures, cursor, show_focus_point))
        .unwrap_or_else(|| {
            fitted_picture(
                pictures,
                state.window.stage_size(),
                cursor,
                show_focus_point,
                !zoomed,
                display_scale,
            )
        });
    let without_picture = (pictures.has_nothing_to_show_of(cursor)
        || pictures.photos.is_video(cursor))
    .then(|| no_picture::spoken_state(pictures, cursor));
    let stage = el()
        .key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout_tx(State::resize_stage)
        .on_wheel(State::wheel_over_stage)
        .on_magnify(State::magnify_stage)
        .on_double_press(State::double_click_stage)
        .on_smart_magnify(State::double_tap_stage)
        .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(state.browsing.cursor(), press, transaction);
        })
        .child(picture);
    let stage = match state.photos.record(cursor) {
        Some(record) => stage.label(photo_accessible_name(
            record,
            &state.uploads.marks,
            without_picture,
            false,
        )),
        None => stage,
    };
    match zoomed {
        true => stage
            .on_drag(State::drag_zoomed_picture)
            .cursor(pan_cursor(state.browsing.zoom_is_grabbed())),
        false => stage,
    }
}

pub(super) fn pan_cursor(zoom_is_grabbed: bool) -> Cursor {
    match zoom_is_grabbed {
        true => Cursor::Grabbing,
        false => Cursor::Grab,
    }
}

fn zoomed_picture(
    picture: ZoomedPicture,
    pictures: PictureSources,
    index: usize,
    show_focus_point: bool,
) -> El {
    let ([left, top], [width, height]) = (picture.origin, picture.size);
    let area = el()
        .key("zoomed-picture")
        .absolute(left, top)
        .size(width, height);
    let turns = pictures.photos.turns_of(index);
    let detail = picture
        .detail
        .map(|detail| detail_layer(index, turns, &detail, [width, height]));
    let layers = layered_picture(
        pictures.thumbnails,
        turns,
        index,
        &picture.texture,
        area,
        width,
        height,
    )
    .children(peaking_overlay(picture.marks, index, turns, width, height))
    .children(detail)
    .children(focus_frames(
        show_focus_point,
        pictures,
        index,
        width,
        height,
    ));
    cover().key("zoom").clip_rounded(0.0).child(layers)
}

fn fitted_picture(
    pictures: PictureSources,
    stage_size: [f32; 2],
    index: usize,
    show_focus_point: bool,
    draggable_out: bool,
    display_scale: f32,
) -> El {
    let fitted = fitted_area(stage_size);
    let ([left, top], [width, height]) = (fitted.origin, fitted.size);
    let area = el().key("fitted").absolute(left, top).size(width, height);
    let whole_picture =
        |area: El, [width, height]: [f32; 2]| {
            photo_layers(pictures, index, area, [width, height], display_scale).children(
                focus_frames(show_focus_point, pictures, index, width, height),
            )
        };
    let in_the_area = Area {
        origin: [0.0, 0.0],
        size: [width, height],
    };
    let cropped = pictures.framed_crop_of(index, in_the_area);
    let picture = match cropped {
        _ if pictures.has_nothing_to_show_of(index) => area.child(no_picture::placeholder(
            pictures,
            index,
            width,
            height,
            "stage-unreadable".to_owned(),
        )),
        Some(framed) => {
            let [left, top] = framed.frame.origin;
            let window = crop_window(framed, "stage-crop".to_owned(), |size| {
                whole_picture(el(), size)
            });
            area.child(window.absolute(left, top))
        }
        None => whole_picture(area, [width, height]),
    }
    .on_double_press(State::double_click_fitted_picture);
    match draggable_out {
        true => picture.drag_out(move |state: &State| state.drag_out_of_photo(index)),
        false => picture,
    }
}

pub(super) fn photo_layers(
    pictures: PictureSources,
    index: usize,
    area: El,
    [width, height]: [f32; 2],
    display_scale: f32,
) -> El {
    if pictures.photos.is_video(index) {
        let video = video_layers(pictures, index, [width, height], display_scale);
        return area.child(video);
    }
    let turns = pictures.photos.turns_of(index);
    let image = pictures.loupe.images.get(&index);
    // A crop may be shown from more pixels than the screen picture has, whose marks would not
    // be those of these.
    let marks = image
        .filter(|image| image.detail_requested().is_none())
        .and_then(|image| {
            let textures = &image.textures;
            textures.screen_marks.over(&textures.screen)
        });
    let detail = zoomed_detail_of(pictures.photos, pictures.loupe, index)
        .map(|detail| detail_layer(index, turns, &detail, [width, height]));
    unmarked_layers(pictures, index, area, [width, height])
        .children(peaking_overlay(marks, index, turns, width, height))
        .children(detail)
}

pub(super) fn unmarked_layers(
    pictures: PictureSources,
    index: usize,
    area: El,
    [width, height]: [f32; 2],
) -> El {
    let turns = pictures.photos.turns_of(index);
    match pictures.loupe.images.get(&index) {
        Some(image) => layered_picture(
            pictures.thumbnails,
            turns,
            index,
            &image.textures.screen,
            area,
            width,
            height,
        ),
        None => area.children(thumbnail_underlay(
            pictures.thumbnails,
            turns,
            index,
            width,
            height,
        )),
    }
}

fn video_layers(pictures: PictureSources, index: usize, frame: [f32; 2], display_scale: f32) -> El {
    let unturned = QuarterTurns::default();
    video_tile(
        pictures,
        index,
        frame,
        display_scale,
        format!("large-video{index}"),
        |area, [width, height]| match pictures.loupe.images.get(&index) {
            Some(image) => layered_picture(
                pictures.thumbnails,
                unturned,
                index,
                &image.textures.screen,
                area,
                width,
                height,
            ),
            None => area.children(thumbnail_underlay(
                pictures.thumbnails,
                unturned,
                index,
                width,
                height,
            )),
        },
    )
}

pub(super) fn layered_picture(
    thumbnails: &ThumbnailCache,
    turns: QuarterTurns,
    index: usize,
    texture: &Pixels,
    area: El,
    width: f32,
    height: f32,
) -> El {
    let picture = turned_picture(texture, turns, width, height).key("picture");
    area.children(
        thumbnail_underlay(thumbnails, turns, index, width, height)
            .into_iter()
            .chain([picture]),
    )
}

pub(super) fn detail_layer(
    index: usize,
    turns: QuarterTurns,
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
            turns,
            detail_width,
            detail_height,
        ))
        .children(peaking_overlay(
            detail.marks.clone(),
            index,
            turns,
            detail_width,
            detail_height,
        ))
}

fn thumbnail_underlay(
    thumbnails: &ThumbnailCache,
    turns: QuarterTurns,
    index: usize,
    width: f32,
    height: f32,
) -> Option<El> {
    let thumbnail = thumbnails.peek(index)?;
    Some(turned_picture(&thumbnail, turns, width, height))
}
