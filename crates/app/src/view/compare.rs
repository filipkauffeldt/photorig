use cull_core::ImageRecord;
use rune::{Color, El, Tx, col, el, row, spacer, text};

use super::marks::{label_dot, rating_stars, tag_square};
use super::picture::{fitted_size, shown_aspect};
use super::single::photo_layers;
use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub(super) fn compare_view(state: &State) -> El {
    let panes = state.compare_panes.len().max(1) as f32;
    let gaps = (panes - 1.0) * size::GAP_X;
    let pane_width = (state.stage_size[0] - 2.0 * size::SHEET_PAD - gaps) / panes;
    let picture_height = state.stage_size[1] - 2.0 * space::L - size::CAPTION - size::CAPTION_GAP;
    row()
        .key("compare")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(size::SHEET_PAD)
        .py(space::L)
        .gap(size::GAP_X)
        .on_layout(|state: &mut State, rect| state.stage_size = [rect[2], rect[3]])
        .children(state.compare_panes.iter().filter_map(|&index| {
            let record = state.records.get(index)?;
            Some(pane(
                state,
                index,
                record,
                (pane_width.floor().max(0.0), picture_height.max(0.0)),
            ))
        }))
}

fn pane(state: &State, index: usize, record: &ImageRecord, (width, height): (f32, f32)) -> El {
    let active = index == state.cursor;
    let outline = if active {
        colors().text
    } else {
        Color::TRANSPARENT
    };
    let (photo_width, photo_height) = fitted_size(shown_aspect(state, index), width, height);
    let area = el().size(photo_width, photo_height);
    let photo = photo_layers(state, index, area, photo_width, photo_height)
        .radius(size::IMAGE_RADIUS)
        .outline(size::OUTLINE, size::OUTLINE_OFFSET, outline);
    let picture = el().size(width, height).center().child(photo);
    col()
        .key(format!("pane{index}"))
        .w(width)
        .gap(size::CAPTION_GAP)
        .child(picture)
        .child(pane_caption(state, index, record, active))
        .drag_out(move |state: &State| state.drag_out_of_photo(index))
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_double_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_single_view();
        })
}

fn pane_caption(state: &State, index: usize, record: &ImageRecord, active: bool) -> El {
    let ink = if active { colors().text } else { colors().dim };
    row()
        .w_full()
        .h(size::CAPTION)
        .gap(space::S)
        .center_y()
        .child(
            text(state.image_name(index))
                .font(type_::MONO)
                .color(ink)
                .truncate_head(),
        )
        .child(spacer())
        .children((record.rating.0 > 0).then(|| rating_stars(record.rating.0)))
        .children(record.label.map(label_dot))
        .child(tag_square(record.tagged))
}
