use photorig_core::ImageRecord;
use rune::{Color, El, GrowthSpec, MagnifyEvent, ScrollSpec, Tx, WheelEvent, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use super::crop::crop_outline;
use super::marks::grouped_thousands;
use super::marks::{cover, earned_stars, label_dot, speaker_mark, tag_square, upload_mark_of};
use super::name_cut::cut_name;
use super::picture::turned_picture;
use crate::settings::{NameKind, ThumbnailsPerRow};
use crate::state::{GridLayout, GridLine, Placeholder, PointerPosition, State, grid_line_key};
use crate::theme::{colors, kit, size, space, type_};

const WHEEL_POINTS_FOR_THE_WHOLE_SIZE_RANGE: f32 = 600.0;
const NOTCHES_ACROSS_THE_WHOLE_SIZE_RANGE: u32 =
    (ThumbnailsPerRow::MOST - ThumbnailsPerRow::FEWEST) as u32;

pub(super) fn thumbnail_grid(state: &State) -> El {
    if state.library_is_empty() {
        return empty_library();
    }
    if state.browsing.order().grid().is_empty() {
        return empty_grid();
    }
    let report_scroll_offset = state.browsing.grid().scroll_offset_reporter();
    col()
        .key("grid")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| report_scroll_offset(position.offset[1]))
        .on_layout_tx(|state: &mut State, rect, transaction: &mut Tx| {
            let scale = transaction.scale();
            state.resize_grid(rect[2], rect[3], scale, transaction)
        })
        .on_wheel(scale_on_command_wheel)
        .on_magnify(scale_on_pinch)
        .child(virtual_rows_of_cells(state))
}

fn scale_on_command_wheel(state: &mut State, wheel: WheelEvent, transaction: &mut Tx) -> bool {
    if !wheel.mods.cmd && !wheel.mods.ctrl {
        return false;
    }
    let current = state.settings.general.thumbnails_per_row;
    let per_row = match wheel.notch {
        true => stepped_by_notches(current, wheel.dy.signum() as i32),
        false => ThumbnailsPerRow::from_size_fraction(
            current.size_fraction() + wheel.dy / WHEEL_POINTS_FOR_THE_WHOLE_SIZE_RANGE,
        ),
    };
    scale_around(state, per_row, (wheel.x, wheel.y), transaction);
    true
}

fn scale_on_pinch(state: &mut State, pinch: MagnifyEvent, transaction: &mut Tx) -> bool {
    let current = state.settings.general.thumbnails_per_row;
    let per_row = match whole_notches(&pinch) {
        Some(notches) => stepped_by_notches(current, notches),
        None => ThumbnailsPerRow::new(current.count() / (1.0 + pinch.delta).max(0.1)),
    };
    scale_around(state, per_row, (pinch.x, pinch.y), transaction);
    true
}

fn whole_notches(pinch: &MagnifyEvent) -> Option<i32> {
    pinch
        .ticks
        .filter(|ticks| ticks.is_finite() && *ticks != 0.0 && ticks.fract() == 0.0)
        .map(|ticks| ticks as i32)
}

fn stepped_by_notches(current: ThumbnailsPerRow, notches: i32) -> ThumbnailsPerRow {
    let steps = notches
        .unsigned_abs()
        .min(NOTCHES_ACROSS_THE_WHOLE_SIZE_RANGE);
    (0..steps).fold(current, |per_row, _| match notches > 0 {
        true => per_row.one_fewer(),
        false => per_row.one_more(),
    })
}

fn scale_around(
    state: &mut State,
    per_row: ThumbnailsPerRow,
    (x, y): (f32, f32),
    transaction: &mut Tx,
) {
    transaction.instant();
    state.resize_thumbnails(per_row, Some(PointerPosition { x, y }), transaction);
}

fn empty_library() -> El {
    let open_folder = Button::new("Open folder")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .build(kit())
        .key("open-folder-empty");
    el().key("empty-library")
        .grow(1.0)
        .h_full()
        .center()
        .child(open_folder)
}

fn empty_grid() -> El {
    el().grow(1.0)
        .h_full()
        .center()
        .child(text("No images").font(type_::CRUMB).color(colors().muted))
}

fn virtual_rows_of_cells(state: &State) -> El {
    let layout = state.grid_layout();
    let lines = state.grid_lines();
    let section_starts: Vec<usize> = (state.browsing.order().sections().iter())
        .map(|section| section.positions.start)
        .collect();
    col()
        .key("rows")
        .w_full()
        .pt(size::GRID_TOP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            lines.count(),
            layout.row_height,
            |state: &State, line| grid_line_key(&state.grid_lines(), line).into(),
            line_of_the_grid,
        )
        .virtual_rows_version((
            layout.columns,
            state.browsing.order().grid().len(),
            layout.row_height.to_bits(),
            section_starts,
        ))
        .on_visible_rows(|state: &mut State, lines| {
            state.show_grid_rows(lines);
            false
        })
}

fn line_of_the_grid(state: &State, line: usize) -> El {
    match state.grid_lines().line(line) {
        Some(GridLine::Heading {
            folder,
            photo_count,
        }) => section_heading(state, folder, photo_count),
        Some(GridLine::Photos { positions }) => row_of_cells(state, positions),
        None => el(),
    }
}

fn section_heading(state: &State, folder: usize, photo_count: usize) -> El {
    let layout = state.grid_layout();
    let name = (state.folder.members.get(folder))
        .map(|path| crate::library::file_name(path))
        .unwrap_or_default();
    row()
        .w_full()
        .h(size::GROUP_HEADING)
        .pl(layout.side_margin)
        .pr(layout.side_margin)
        .pt(space::L)
        .gap(space::M)
        .center_y()
        .child(
            cut_name(
                text(name).key(format!("section{folder}-name")).shrink(),
                NameKind::Folder,
                state,
            )
            .font(type_::SECONDARY)
            .color(colors().muted),
        )
        .child(
            text(grouped_thousands(photo_count))
                .key(format!("section{folder}-count"))
                .font(type_::MONO)
                .color(colors().dim),
        )
        .child(el().grow(1.0).h(size::HAIRLINE).fill(colors().line))
}

fn row_of_cells(state: &State, positions: std::ops::Range<usize>) -> El {
    let layout = state.grid_layout();
    let indices = state
        .browsing
        .order()
        .grid()
        .get(positions)
        .unwrap_or_default();
    row()
        .w_full()
        .h(layout.row_height)
        .pl(layout.side_margin)
        .gap(size::GAP_X)
        .children(
            indices
                .iter()
                .filter_map(|&index| Some(cell(state, index, state.photos.record(index)?, layout))),
        )
}

fn cell(state: &State, index: usize, record: &ImageRecord, layout: GridLayout) -> El {
    let cell = col()
        .key(format!("c{index}"))
        .w(layout.cell_width)
        .gap(size::CAPTION_GAP)
        .child(picture_frame(state, index, layout))
        .child(caption(state, index, record));
    if state.photos.placeholders().contains(index) {
        return cell;
    }
    cell.hover_group()
        .drag_out(move |state: &State| state.drag_out_from_thumbnail(index))
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_double_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_single_view();
        })
        .on_secondary_press(move |state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(index, press, transaction);
        })
}

pub(super) fn selection_outline(state: &State, index: usize) -> Color {
    let focused = index == state.browsing.cursor();
    let selected = state.browsing.selection().contains(index);
    match (focused, selected) {
        (true, true) => colors().text,
        (false, true) => colors().muted,
        (true, false) => colors().line_strong,
        (false, false) => Color::TRANSPARENT,
    }
}

fn picture_frame(state: &State, index: usize, layout: GridLayout) -> El {
    let frame = el().w_full().h(layout.frame_height);
    let frame = match state.photos.placeholders().contains(index) {
        true => frame
            .key(format!("placeholder{index}"))
            .fill(colors().raised)
            .radius(size::PLACEHOLDER_RADIUS),
        false => {
            let texture =
                state
                    .thumbnails
                    .texture_at(index, state.grid_thumbnail_edge(), &state.loader);
            frame
                .radius(size::IMAGE_RADIUS)
                .child(placeholder())
                .child(turned_picture(
                    &texture,
                    state.photos.turns_of(index),
                    layout.cell_width,
                    layout.frame_height,
                ))
                .children(crop_outline(
                    state,
                    index,
                    layout.cell_width,
                    layout.frame_height,
                    format!("crop{index}"),
                ))
        }
    };
    frame.outline(
        size::OUTLINE,
        size::OUTLINE_OFFSET,
        selection_outline(state, index),
    )
}

fn placeholder() -> El {
    cover().center().child(
        el().size(size::PLACEHOLDER, size::PLACEHOLDER)
            .radius(size::PLACEHOLDER_RADIUS)
            .fill(colors().raised),
    )
}

fn caption(state: &State, index: usize, record: &ImageRecord) -> El {
    let ink = if index == state.browsing.cursor() && !state.photos.placeholders().contains(index) {
        colors().text
    } else {
        colors().dim
    };
    let caption = row()
        .w_full()
        .h(size::CAPTION)
        .gap(size::MARKS_GAP)
        .center_y()
        .child(
            cut_name(
                text(state.photos.image_name(index))
                    .key(format!("name{index}"))
                    .grow(1.0),
                NameKind::File,
                state,
            )
            .font(type_::MONO)
            .color(ink)
            .group_color(colors().text),
        );
    match state.photos.placeholders().get(index) {
        Some(placeholder) => caption.child(
            text(placeholder_label(placeholder))
                .font(type_::SMALL)
                .color(colors().dim),
        ),
        None => caption.child(
            row()
                .key(format!("marks{index}"))
                .gap(size::MARKS_GAP)
                .center_y()
                .children(culling_marks(state, index, record)),
        ),
    }
}

fn placeholder_label(placeholder: Placeholder) -> &'static str {
    match placeholder {
        Placeholder::Copying => "copying",
        Placeholder::Failed => "failed",
        Placeholder::Withdrawn => "",
    }
}

fn culling_marks(state: &State, index: usize, record: &ImageRecord) -> impl Iterator<Item = El> {
    let memo = record
        .voice_memo
        .is_some()
        .then(|| speaker_mark(size::MEMO_MARK).key(format!("memo{index}")));
    let stars = earned_stars(record.rating.0, type_::CELL_STARS);
    let dot = record.label.map(label_dot);
    let upload = upload_mark_of(state, &record.path, size::UPLOAD_MARK, "", index);
    [memo, stars, dot, upload, Some(tag_square(record.tagged))]
        .into_iter()
        .flatten()
}
