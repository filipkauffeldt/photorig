use cull_core::ImageRecord;
use rune::{Color, El, GrowthSpec, ScrollSpec, SurfaceFit, Tx, col, el, row, text};

use super::marks::{cover, label_dot, rating_stars, tag_square};
use crate::state::{GridLayout, State, grid_row_key};
use crate::theme::{colors, size, space, type_};

pub(super) fn thumbnail_grid(state: &State) -> El {
    if state.records.is_empty() {
        return empty_folder();
    }
    let scroll_offset = state.grid.scroll_offset.clone();
    col()
        .key("grid")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| scroll_offset.set(position.offset[1]))
        .on_layout_tx(|state: &mut State, rect, transaction: &mut Tx| {
            state.resize_grid(rect[2], transaction)
        })
        .child(virtual_rows_of_cells(state))
}

fn empty_folder() -> El {
    el().grow(1.0)
        .h_full()
        .center()
        .child(text("No images").font(type_::CRUMB).color(colors().muted))
}

// Rune virtualizes rows, not a 2D grid, so one row of cells is the virtual unit.
fn virtual_rows_of_cells(state: &State) -> El {
    let layout = state.grid_layout();
    let row_count = state.image_count().div_ceil(layout.columns);
    col()
        .key("rows")
        .w_full()
        .pt(size::GRID_TOP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            row_count,
            layout.row_height,
            |_: &State, row| grid_row_key(row).into(),
            row_of_cells,
        )
        .virtual_rows_version((layout.columns, state.image_count()))
        .on_visible_rows(|state: &mut State, rows| {
            state.show_grid_rows(rows);
            false
        })
}

fn row_of_cells(state: &State, row_index: usize) -> El {
    let layout = state.grid_layout();
    let first = row_index * layout.columns;
    let end = (first + layout.columns).min(state.image_count());
    row()
        .w_full()
        .h(layout.row_height)
        .px(size::SHEET_PAD)
        .gap(size::GAP_X)
        .children(
            (first..end)
                .filter_map(|index| Some(cell(state, index, state.records.get(index)?, layout))),
        )
}

fn cell(state: &State, index: usize, record: &ImageRecord, layout: GridLayout) -> El {
    col()
        .key(format!("c{index}"))
        .w(layout.cell_width)
        .gap(size::CAPTION_GAP)
        .child(picture_frame(state, index, layout))
        .child(caption(state, index, record))
        .hover_group()
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.select(index);
        })
        .on_double_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_single_view();
        })
}

fn picture_frame(state: &State, index: usize, layout: GridLayout) -> El {
    let outline = if index == state.cursor {
        colors().text
    } else {
        Color::TRANSPARENT
    };
    let frame = el().w_full().h(layout.frame_height);
    let frame = match state.copying.contains(&index) {
        true => frame.fill(colors().raised).radius(size::PLACEHOLDER_RADIUS),
        false => frame
            .radius(size::IMAGE_RADIUS)
            .child(placeholder())
            .child(cover().pixels_fit(
                &state.thumbnails.texture(index, &state.loader),
                SurfaceFit::Fit,
            )),
    };
    frame.outline(size::OUTLINE, size::OUTLINE_OFFSET, outline)
}

fn placeholder() -> El {
    cover().center().child(
        el().size(size::PLACEHOLDER, size::PLACEHOLDER)
            .radius(size::PLACEHOLDER_RADIUS)
            .fill(colors().raised),
    )
}

fn caption(state: &State, index: usize, record: &ImageRecord) -> El {
    let ink = if index == state.cursor {
        colors().text
    } else {
        colors().dim
    };
    let caption = row()
        .w_full()
        .h(size::CAPTION)
        .gap(space::S)
        .center_y()
        .child(
            text(state.image_name(index))
                .grow(1.0)
                .truncate()
                .font(type_::MONO)
                .color(ink)
                .group_color(colors().text),
        );
    match state.copying.contains(&index) {
        true => caption.child(text("copying").font(type_::SMALL).color(colors().dim)),
        false => caption.children(culling_marks(record)),
    }
}

fn culling_marks(record: &ImageRecord) -> impl Iterator<Item = El> {
    let stars = (record.rating.0 > 0).then(|| rating_stars(record.rating.0));
    let dot = record.label.map(label_dot);
    [stars, dot, Some(tag_square(record.tagged))]
        .into_iter()
        .flatten()
}
