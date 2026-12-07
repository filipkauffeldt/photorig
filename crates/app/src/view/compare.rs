use cull_core::ImageRecord;
use rune::{Color, El, Tx, col, el, row, spacer, text};

use super::marks::{label_dot, rating_stars, tag_square};
use super::name_cut::cut_name;
use super::picture::{fitted_size, shown_aspect, turned_picture};
use super::single::{layered_picture, pan_cursor, photo_layers};
use crate::settings::NameKind;
use crate::state::{State, ZoomedDetail, ZoomedPicture};
use crate::theme::{colors, size, space, type_};

pub(super) fn compare_view(state: &State, display_scale: f32) -> El {
    let pane_size = state.compare_pane_size();
    row()
        .key("compare")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(size::SHEET_PAD)
        .py(space::L)
        .gap(size::GAP_X)
        .on_layout(|state: &mut State, rect| state.stage_size = [rect[2], rect[3]])
        .on_wheel(State::wheel_over_compare)
        .children(
            state
                .compare_panes
                .iter()
                .enumerate()
                .filter_map(|(position, &index)| {
                    let record = state.records.get(index)?;
                    let zoomed = state.zoomed_pane_picture(position, display_scale);
                    Some(pane(state, index, record, pane_size, zoomed))
                }),
        )
}

fn pane(
    state: &State,
    index: usize,
    record: &ImageRecord,
    [width, height]: [f32; 2],
    zoomed: Option<ZoomedPicture>,
) -> El {
    let active = index == state.cursor;
    let outline = if active {
        colors().text
    } else {
        Color::TRANSPARENT
    };
    let is_zoomed = zoomed.is_some();
    let stage = el()
        .key(format!("pane-stage{index}"))
        .size(width, height)
        .center();
    let stage = match zoomed {
        Some(zoomed) => stage
            .radius(size::IMAGE_RADIUS)
            .outline(size::OUTLINE, size::OUTLINE_OFFSET, outline)
            .child(
                el().size(width, height)
                    .clip_rounded(size::IMAGE_RADIUS)
                    .child(zoomed_pane_picture(state, index, zoomed)),
            ),
        None => stage.child(fitted_pane_picture(state, index, [width, height], outline)),
    };
    let pane = col()
        .key(format!("pane{index}"))
        .w(width)
        .gap(size::CAPTION_GAP)
        .child(stage)
        .child(pane_caption(state, index, record, active))
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_double_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_single_view();
        });
    match is_zoomed {
        true => pane
            .on_drag(State::drag_zoomed_picture)
            .cursor(pan_cursor(state)),
        false => pane.drag_out(move |state: &State| state.drag_out_of_photo(index)),
    }
}

fn fitted_pane_picture(
    state: &State,
    index: usize,
    [width, height]: [f32; 2],
    outline: Color,
) -> El {
    let (photo_width, photo_height) = fitted_size(shown_aspect(state, index), width, height);
    let area = el().size(photo_width, photo_height);
    photo_layers(state, index, area, photo_width, photo_height)
        .radius(size::IMAGE_RADIUS)
        .outline(size::OUTLINE, size::OUTLINE_OFFSET, outline)
}

fn zoomed_pane_picture(state: &State, index: usize, zoomed: ZoomedPicture) -> El {
    let ([left, top], [width, height]) = (zoomed.origin, zoomed.size);
    let area = el()
        .key(format!("zoomed-pane{index}"))
        .absolute(left, top)
        .size(width, height);
    let detail = zoomed
        .detail
        .map(|detail| detail_layer(state, index, &detail, [width, height]));
    layered_picture(state, index, &zoomed.texture, area, width, height).children(detail)
}

fn detail_layer(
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
            state.turns_of(index),
            detail_width,
            detail_height,
        ))
}

fn pane_caption(state: &State, index: usize, record: &ImageRecord, active: bool) -> El {
    let ink = if active { colors().text } else { colors().dim };
    row()
        .w_full()
        .h(size::CAPTION)
        .gap(space::S)
        .center_y()
        .child(cut_name(
            text(state.image_name(index))
                .key(format!("pane-name{index}"))
                .font(type_::MONO)
                .color(ink),
            NameKind::File,
            state,
        ))
        .child(spacer())
        .children((record.rating.0 > 0).then(|| rating_stars(record.rating.0)))
        .children(record.label.map(label_dot))
        .child(tag_square(record.tagged))
}
