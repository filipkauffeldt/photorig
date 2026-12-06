use cull_core::ImageRecord;
use rune::{Cursor, El, Pixels, SurfaceFit, Tx, col, el, row, spacer};

use super::crop::crop_outline;
use super::focus::focus_frames;
use super::grid::selection_outline;
use super::marks::{cover, earned_stars, speaker_mark, upload_mark_of};
use super::picture::{shown_aspect, turned_picture};
use super::resize_handle::resize_handle;
use crate::settings::PanelEdge;
use crate::state::State;
use crate::theme::{self, colors, size, space, type_};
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
        .on_layout(|state: &mut State, rect| state.stage_size = [rect[2], rect[3]])
        .on_wheel(State::wheel_over_stage)
        .on_magnify(State::magnify_stage)
        .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(state.cursor, press, transaction);
        })
        .child(picture);
    match zoomed {
        true => stage
            .on_drag(State::drag_zoomed_picture)
            .cursor(pan_cursor(state)),
        false => stage,
    }
}

fn pan_cursor(state: &State) -> Cursor {
    match state.loupe.zoom.is_grabbed() {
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
    let layers = layered_picture(state, state.cursor, &picture.texture, area, width, height)
        .children(focus_frames(state, state.cursor, width, height));
    Some(cover().key("zoom").clip_rounded(0.0).child(layers))
}

fn fitted_picture(state: &State, draggable_out: bool) -> El {
    let fitted = fitted_area(state.stage_size);
    let ([left, top], [width, height]) = (fitted.origin, fitted.size);
    let area = el().key("fitted").absolute(left, top).size(width, height);
    let outline = crop_outline(state, state.cursor, width, height, "stage-crop".to_owned());
    let picture = photo_layers(state, state.cursor, area, width, height)
        .children(outline)
        .children(focus_frames(state, state.cursor, width, height));
    match draggable_out {
        true => {
            let index = state.cursor;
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

fn layered_picture(
    state: &State,
    index: usize,
    texture: &Pixels,
    area: El,
    width: f32,
    height: f32,
) -> El {
    let picture = turned_picture(texture, state.turns_of(index), width, height).key("picture");
    area.children(
        thumbnail_underlay(state, index, width, height)
            .into_iter()
            .chain([picture]),
    )
}

fn thumbnail_underlay(state: &State, index: usize, width: f32, height: f32) -> Option<El> {
    let thumbnail = state.thumbnails.peek(index)?;
    Some(turned_picture(
        &thumbnail,
        state.turns_of(index),
        width,
        height,
    ))
}

// Rune has no horizontal virtual list, so only the frames that fit are built.
fn filmstrip(state: &State) -> El {
    row()
        .key("filmstrip")
        .w_full()
        .h(state.panel_length(PanelEdge::Filmstrip))
        .px(size::SHEET_PAD)
        .gap(size::STRIP_GAP)
        .center_y()
        .justify_center()
        .clip_rounded(0.0)
        .on_wheel(State::wheel_through_photos)
        .children(
            filmstrip_window(state)
                .into_iter()
                .filter_map(|index| Some(filmstrip_frame(state, index, state.records.get(index)?))),
        )
}

fn frame_width(state: &State, index: usize) -> f32 {
    let aspect = shown_aspect(state, index).clamp(size::STRIP_NARROWEST, size::STRIP_WIDEST);
    (state.filmstrip_frame_height() * aspect).round()
}

fn filmstrip_window(state: &State) -> Vec<usize> {
    let Some(current) = state.order.position_of(state.cursor) else {
        return Vec::new();
    };
    let room = state.stage_size[0] - 2.0 * size::SHEET_PAD;
    let width_at = |position: usize| {
        let index = state.order.get(position)?;
        Some(frame_width(state, index) + size::STRIP_GAP)
    };
    let (mut first, mut end) = (current, current + 1);
    let mut used = width_at(current).unwrap_or_default();
    loop {
        let before = first.checked_sub(1).and_then(width_at);
        let after = width_at(end);
        let prefers_after = end - current <= current - first || before.is_none();
        let next = match prefers_after && after.is_some() {
            true => after.map(|width| (width, false)),
            false => before.map(|width| (width, true)),
        };
        let Some((width, goes_before)) = next.filter(|&(width, _)| used + width <= room) else {
            break;
        };
        used += width;
        match goes_before {
            true => first -= 1,
            false => end += 1,
        }
    }
    state.order.visible()[first..end].to_vec()
}

fn filmstrip_frame(state: &State, index: usize, record: &ImageRecord) -> El {
    let width = frame_width(state, index);
    let current = index == state.cursor;
    col()
        .key(format!("s{index}"))
        .w(width)
        .gap(space::S)
        .child(
            filmstrip_picture(state, index, width)
                .outline(
                    size::OUTLINE,
                    size::OUTLINE_OFFSET,
                    selection_outline(state, index),
                )
                .opacity(if current { 1.0 } else { size::STRIP_DIMMED }),
        )
        .child(filmstrip_marks(state, index, record))
        .drag_out(move |state: &State| state.drag_out_from_thumbnail(index))
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_secondary_press(move |state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(index, press, transaction);
        })
}

fn filmstrip_picture(state: &State, index: usize, width: f32) -> El {
    let frame_height = state.filmstrip_frame_height();
    let frame = el().w(width).h(frame_height).radius(size::IMAGE_RADIUS);
    let texture = state.thumbnails.any_texture(index, &state.loader);
    let turns = state.turns_of(index);
    let picture = match texture.size() {
        (0, 0) => cover().pixels_fit(&texture, SurfaceFit::Fit),
        _ => turned_picture(&texture, turns, width, frame_height),
    };
    let outline = crop_outline(
        state,
        index,
        width,
        frame_height,
        format!("strip-crop{index}"),
    );
    frame.child(picture).children(outline)
}

fn filmstrip_marks(state: &State, index: usize, record: &ImageRecord) -> El {
    let stars = earned_stars(record.rating.0, type_::SMALL_STARS)
        .map(|stars| stars.key(format!("strip-stars{index}")));
    let dot = record.label.map(|label| {
        el().key(format!("strip-dot{index}"))
            .size(size::STRIP_DOT, size::STRIP_DOT)
            .radius(size::STRIP_DOT / 2.0)
            .fill(theme::label_color(label))
    });
    let upload = upload_mark_of(state, &record.path, true);
    let tag = el()
        .key(format!("tag{index}"))
        .size(size::STRIP_TAG, size::STRIP_TAG)
        .radius(size::IMAGE_RADIUS);
    let tag = match record.tagged {
        true => tag.fill(colors().text),
        false => tag.border(size::HAIRLINE, colors().dim),
    };
    let memo = record
        .voice_memo
        .is_some()
        .then(|| speaker_mark(size::STRIP_MEMO_MARK).key(format!("strip-memo{index}")));
    row()
        .w_full()
        .h(size::STRIP_MARKS)
        .gap(size::MARKS_GAP)
        .center_y()
        .children(memo)
        .children(stars)
        .child(spacer())
        .children(dot)
        .children(upload)
        .child(tag)
}
