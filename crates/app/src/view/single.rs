use cull_core::ImageRecord;
use rune::{El, SurfaceFit, Tx, col, el, row, spacer};

use super::crop::crop_outline;
use super::focus::focus_frames;
use super::grid::selection_outline;
use super::marks::{cover, earned_stars, speaker_mark, upload_mark_of};
use super::picture::{shown_aspect, turned_picture};
use super::resize_handle::resize_handle;
use crate::settings::PanelEdge;
use crate::state::State;
use crate::theme::{self, colors, size, space, type_};

pub(super) fn single_view(state: &State, zoomed: bool, display_scale: f32) -> El {
    col()
        .key("single")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(stage(state, zoomed, display_scale).on_wheel(State::wheel_through_photos_at_fit))
        .child(resize_handle(PanelEdge::Filmstrip))
        .child(filmstrip(state))
}

fn stage(state: &State, zoomed: bool, display_scale: f32) -> El {
    let picture = match zoomed {
        true => actual_pixels(state, display_scale),
        false => None,
    };
    el().key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout(|state: &mut State, rect| state.stage_size = [rect[2], rect[3]])
        .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(state.cursor, press, transaction);
        })
        .child(picture.unwrap_or_else(|| fitted_picture(state)))
}

fn actual_pixels(state: &State, display_scale: f32) -> Option<El> {
    let image = state.loupe.images.get(&state.cursor)?;
    let (width, height) = state.zoomed_content_size(display_scale)?;
    let content = el()
        .size(width, height)
        .child(turned_picture(
            &image.textures.full,
            state.turns_of(state.cursor),
            width,
            height,
        ))
        .children(focus_frames(state, state.cursor, width, height));
    Some(cover().key("zoom").scroll_xy().child(content))
}

fn fitted_picture(state: &State) -> El {
    let width = state.stage_size[0] - 2.0 * size::SHEET_PAD;
    let height = state.stage_size[1] - space::XS - space::L;
    let area = el()
        .key("fitted")
        .absolute(size::SHEET_PAD, space::XS)
        .size(width.max(0.0), height.max(0.0));
    let outline = crop_outline(state, state.cursor, width, height, "stage-crop".to_owned());
    photo_layers(state, state.cursor, area, width, height)
        .children(outline)
        .children(focus_frames(state, state.cursor, width, height))
}

pub(super) fn photo_layers(state: &State, index: usize, area: El, width: f32, height: f32) -> El {
    let turns = state.turns_of(index);
    let thumbnail_underlay = state
        .thumbnails
        .peek(index)
        .map(|thumbnail| turned_picture(&thumbnail, turns, width, height));
    let loaded_picture =
        state.loupe.images.get(&index).map(|image| {
            turned_picture(&image.textures.screen, turns, width, height).key("picture")
        });
    area.children(thumbnail_underlay.into_iter().chain(loaded_picture))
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
    let upload = upload_mark_of(state, record.id, true);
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
