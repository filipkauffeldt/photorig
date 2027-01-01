use std::borrow::Cow;

use photorig_core::ImageRecord;
use rune::{
    Color, El, GridSection, GridSectionItem, MagnifyEvent, ScrollSpec, SurfaceFit, Tx, WheelEvent,
    col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, ScrollBar};

use super::crop::crop_window;
use super::files_not_shown::empty_grid_details;
use super::marks::grouped_thousands;
use super::marks::{
    cover, crop_mark, earned_stars, label_dot, picture_opacity, speaker_mark,
    tag_flag_beside_the_rating, upload_mark_of,
};
use super::name_cut::cut_to;
use super::no_picture;
use super::photo_name::photo_accessible_name;
use super::picture::turned_picture;
use super::video::video_tile;
use crate::loader::{Loader, ThumbnailCache};
use crate::settings::{NameKind, NameTruncation};
use crate::state::{
    Browsing, Folder, GridLayout, Loupe, Order, Photos, PictureSources, Placeholder,
    PointerPosition, Selection, State, UploadMarks, cell_key,
};
use crate::theme::{self, colors, kit, size, space, type_};
use crate::thumbnails_per_row::ThumbnailsPerRow;
use crate::zoom_geometry::Area;

const WHEEL_POINTS_FOR_THE_WHOLE_SIZE_RANGE: f32 = 600.0;
const NOTCHES_ACROSS_THE_WHOLE_SIZE_RANGE: u32 =
    (ThumbnailsPerRow::MOST - ThumbnailsPerRow::FEWEST) as u32;

pub(super) fn thumbnail_grid(state: &State) -> El {
    if state.library_is_empty() {
        return empty_library();
    }
    if state.browsing.order().grid().is_empty() {
        return empty_grid(&state.folder, &state.photos);
    }
    let layout = state.grid_layout();
    let report_scroll_offset = state.browsing.grid().scroll_offset_reporter();
    let scroller = col()
        .key("grid")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| report_scroll_offset(position.offset[1]))
        .on_layout_tx(|state: &mut State, rect, transaction: &mut Tx| {
            state.resize_grid(rect[2], rect[3], transaction)
        })
        .on_wheel(scale_on_command_wheel)
        .on_magnify(scale_on_pinch)
        .child(virtual_grid_of_cells(layout, state.browsing.order()));
    theme::grid_scroll_bar_style(layout.row_height)
        .fill_viewport(scroller)
        .child(grid_scroll_hover_zone())
}

fn grid_scroll_hover_zone() -> El {
    el().key("grid-scrollbar-hover")
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(size::SCROLLBAR_HOVER_ZONE)
        .scroll_bar_hover("grid")
}

fn scale_on_command_wheel(state: &mut State, wheel: WheelEvent, transaction: &mut Tx) -> bool {
    if !wheel.mods.cmd && !wheel.mods.ctrl {
        return false;
    }
    let current = state.browsing.grid().thumbnails_per_row();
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
    let current = state.browsing.grid().thumbnails_per_row();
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

fn empty_grid(folder: &Folder, photos: &Photos) -> El {
    let message = match photos.has_photos() && !photos.has_read_every_photo() {
        true => "No matches yet",
        false => "No images",
    };
    let files_not_shown = (!photos.has_photos())
        .then(|| empty_grid_details(&folder.files_not_shown))
        .flatten();
    col()
        .key("empty-grid")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(size::SHEET_PAD)
        .center()
        .gap(space::S)
        .child(text(message).font(type_::CRUMB).color(colors().muted))
        .children(files_not_shown)
}

fn virtual_grid_of_cells(layout: GridLayout, order: &Order) -> El {
    let grid = col()
        .key("rows")
        .w_full()
        .pt(size::GRID_TOP)
        .px(layout.side_margin)
        .gaps(0.0, size::GAP_X);
    let grid = match order.sections().is_empty() {
        true => grid.virtual_grid(
            order.grid().len(),
            (layout.cell_width, layout.row_height),
            |state: &State, position| photo_key_at(&state.browsing, position).into(),
            |state: &State, position| photo_tile_at(state, Some(position)),
        ),
        false => grid.virtual_grid_sections(
            (order.sections().iter()).map(|section| {
                GridSection::new(section.positions.len()).header_height(size::GROUP_HEADING)
            }),
            (layout.cell_width, layout.row_height),
            section_item_key,
            section_item,
        ),
    };
    grid.virtual_grid_cols(layout.columns)
        .scroll_anchor_off_top()
        .virtual_rows_version((
            layout.columns,
            layout.row_height.to_bits(),
            order.grid_fingerprint(),
        ))
        .on_visible_rows(|state: &mut State, items| {
            state.show_grid_items(items);
            false
        })
}

fn section_item_key(state: &State, item: GridSectionItem) -> Cow<'_, str> {
    match item {
        GridSectionItem::Header(section) => {
            let folder = (state.browsing.order().sections().get(section))
                .map_or(section, |section| section.folder);
            format!("g{folder}").into()
        }
        GridSectionItem::Tile { section, index } => {
            match (state.browsing.order()).grid_position_in_section(section, index) {
                Some(position) => photo_key_at(&state.browsing, position).into(),
                None => format!("missing-tile{section}-{index}").into(),
            }
        }
    }
}

fn section_item(state: &State, item: GridSectionItem) -> El {
    match item {
        GridSectionItem::Header(section) => section_heading(state, section),
        GridSectionItem::Tile { section, index } => {
            let position = state
                .browsing
                .order()
                .grid_position_in_section(section, index);
            photo_tile_at(state, position)
        }
    }
}

fn photo_key_at(browsing: &Browsing, position: usize) -> String {
    match browsing.order().grid().get(position) {
        Some(&index) => cell_key(index),
        None => format!("missing-position{position}"),
    }
}

fn section_heading(state: &State, section: usize) -> El {
    let Some(section) = state.browsing.order().sections().get(section) else {
        return el();
    };
    let name = (state.folder.members.get(section.folder))
        .map(|path| crate::library::file_name(path))
        .unwrap_or_default();
    let folder = section.folder;
    row()
        .w_full()
        .h(size::GROUP_HEADING)
        .pt(space::L)
        .gap(space::M)
        .center_y()
        .child(
            cut_to(
                text(name).key(format!("section{folder}-name")).shrink(),
                state.settings.general.truncation_of(NameKind::Folder),
            )
            .font(type_::SECONDARY)
            .color(colors().muted),
        )
        .child(
            text(grouped_thousands(section.positions.len()))
                .key(format!("section{folder}-count"))
                .font(type_::MONO)
                .color(colors().dim),
        )
        .child(el().grow(1.0).h(size::HAIRLINE).fill(colors().line))
}

struct CellParts<'a> {
    photos: &'a Photos,
    loupe: &'a Loupe,
    thumbnails: &'a ThumbnailCache,
    loader: &'a Loader,
    upload_marks: &'a UploadMarks,
    photos_in_grid_order: &'a [usize],
    cursor: usize,
    selection: &'a Selection,
    layout: GridLayout,
    thumbnail_edge: u32,
    display_scale: f32,
    file_name_truncation: NameTruncation,
    show_crop: bool,
}

impl<'a> CellParts<'a> {
    fn of(state: &'a State, layout: GridLayout) -> Self {
        Self {
            photos: &state.photos,
            loupe: &state.loupe,
            thumbnails: &state.thumbnails,
            loader: &state.loader,
            upload_marks: &state.uploads.marks,
            photos_in_grid_order: state.browsing.order().grid(),
            cursor: state.browsing.cursor(),
            selection: state.browsing.selection(),
            layout,
            thumbnail_edge: layout.thumbnail_edge(state.window.display_scale()),
            display_scale: state.window.display_scale(),
            file_name_truncation: state.settings.general.truncation_of(NameKind::File),
            show_crop: state.settings.general.show_crop,
        }
    }

    fn pictures(&self) -> PictureSources<'a> {
        PictureSources {
            photos: self.photos,
            loupe: self.loupe,
            thumbnails: self.thumbnails,
            loader: self.loader,
            show_crop: self.show_crop,
        }
    }
}

fn photo_tile_at(state: &State, position: Option<usize>) -> El {
    let parts = CellParts::of(state, state.grid_layout());
    let photo = position
        .and_then(|position| parts.photos_in_grid_order.get(position))
        .and_then(|&index| Some((index, parts.photos.record(index)?)));
    let Some((index, record)) = photo else {
        return el();
    };
    cell(&parts, index, record)
}

fn cell(parts: &CellParts, index: usize, record: &ImageRecord) -> El {
    let state = parts
        .photos
        .placeholders()
        .get(index)
        .map(placeholder_label)
        .filter(|label| !label.is_empty())
        .or_else(|| {
            (parts.pictures().has_no_thumbnail_of(index) || parts.photos.is_video(index))
                .then(|| no_picture::spoken_state(parts.pictures(), index))
        });
    let is_cropped = parts.pictures().shown_crop_of(index).is_some();
    let cell = col()
        .w(parts.layout.cell_width)
        .h(parts.layout.row_height)
        .gap(size::CAPTION_GAP)
        .child(picture_frame(parts, index))
        .child(caption(parts, index, record, is_cropped))
        .label(photo_accessible_name(
            record,
            parts.upload_marks,
            state,
            is_cropped,
        ));
    if parts.photos.placeholders().contains(index) {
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
        .a11y_selected(parts.selection.contains(index))
}

pub(super) fn selection_outline(cursor: usize, selection: &Selection, index: usize) -> Color {
    let focused = index == cursor;
    let selected = selection.contains(index);
    match (focused, selected) {
        (true, true) => colors().text,
        (false, true) => colors().muted,
        (true, false) => colors().line_strong,
        (false, false) => Color::TRANSPARENT,
    }
}

fn picture_frame(parts: &CellParts, index: usize) -> El {
    let layout = parts.layout;
    let frame = el().w_full().h(layout.frame_height);
    let frame = match parts.photos.placeholders().contains(index) {
        true => frame
            .key(format!("placeholder{index}"))
            .fill(colors().raised)
            .radius(size::PLACEHOLDER_RADIUS),
        false if parts.photos.is_video(index) => frame
            .radius(size::IMAGE_RADIUS)
            .child(video_picture(parts, index)),
        false if parts.pictures().has_no_thumbnail_of(index) => frame
            .radius(size::IMAGE_RADIUS)
            .child(placeholder_tile(parts, index)),
        false => {
            let texture = parts
                .thumbnails
                .texture_at(index, parts.thumbnail_edge, parts.loader);
            let opacity = picture_opacity(parts.photos, index);
            // The loading square would show through a dimmed picture.
            let square = (opacity == 1.0 || texture.size() == (0, 0)).then(placeholder);
            let turns = parts.photos.turns_of(index);
            let cell = Area {
                origin: [0.0, 0.0],
                size: [layout.cell_width, layout.frame_height],
            };
            let cropped = parts.pictures().framed_crop_of(index, cell);
            // It would show around a crop.
            let square = square.filter(|_| cropped.is_none() || texture.size() == (0, 0));
            let picture = match cropped {
                Some(framed) => {
                    let [left, top] = framed.frame.origin;
                    crop_window(framed, format!("crop{index}"), |[width, height]| {
                        el().child(turned_picture(&texture, turns, width, height))
                    })
                    .absolute(left, top)
                }
                None => turned_picture(&texture, turns, layout.cell_width, layout.frame_height),
            };
            frame
                .radius(size::IMAGE_RADIUS)
                .children(square)
                .child(picture.opacity(opacity))
        }
    };
    frame.outline(
        size::OUTLINE,
        size::OUTLINE_OFFSET,
        selection_outline(parts.cursor, parts.selection, index),
    )
}

fn placeholder_tile(parts: &CellParts, index: usize) -> El {
    no_picture::placeholder(
        parts.pictures(),
        index,
        parts.layout.cell_width,
        parts.layout.frame_height,
        format!("unreadable{index}"),
    )
}

fn video_picture(parts: &CellParts, index: usize) -> El {
    // Asking at the cell's size before the clip's picture is known spares a second decode.
    let texture = parts
        .thumbnails
        .texture_at(index, parts.thumbnail_edge, parts.loader);
    if parts.pictures().has_no_thumbnail_of(index) {
        return placeholder_tile(parts, index);
    }
    video_tile(
        parts.pictures(),
        index,
        [parts.layout.cell_width, parts.layout.frame_height],
        parts.display_scale,
        format!("video{index}"),
        |area, _| {
            let loading = (texture.size() == (0, 0)).then(placeholder);
            area.children(loading)
                .child(cover().pixels_fit(&texture, SurfaceFit::Fit))
        },
    )
    .opacity(picture_opacity(parts.photos, index))
}

fn placeholder() -> El {
    cover().center().child(
        el().size(size::PLACEHOLDER, size::PLACEHOLDER)
            .radius(size::PLACEHOLDER_RADIUS)
            .fill(colors().raised),
    )
}

fn caption(parts: &CellParts, index: usize, record: &ImageRecord, is_cropped: bool) -> El {
    let placeholders = parts.photos.placeholders();
    let ink = if index == parts.cursor && !placeholders.contains(index) {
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
            cut_to(
                text(parts.photos.image_name(index))
                    .key(format!("name{index}"))
                    .grow(1.0),
                parts.file_name_truncation,
            )
            .font(type_::MONO)
            .color(ink)
            .group_color(colors().text),
        );
    match placeholders.get(index) {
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
                .children(culling_marks(parts.upload_marks, index, record, is_cropped)),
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

fn culling_marks(
    upload_marks: &UploadMarks,
    index: usize,
    record: &ImageRecord,
    is_cropped: bool,
) -> impl Iterator<Item = El> {
    let memo = record
        .voice_memo
        .is_some()
        .then(|| speaker_mark(size::MEMO_MARK).key(format!("memo{index}")));
    let crop = is_cropped.then(|| crop_mark(size::MEMO_MARK).key(format!("crop-mark{index}")));
    let stars = earned_stars(record.rating, type_::CELL_STARS)
        .map(|stars| stars.key(format!("cell-rating{index}")));
    let dot = record.label.map(label_dot);
    let upload = upload_mark_of(upload_marks, &record.path, size::UPLOAD_MARK, "", index);
    let flag = tag_flag_beside_the_rating(record, size::FLAG)
        .map(|flag| flag.key(format!("cell-tag{index}")));
    [memo, crop, stars, dot, upload, flag].into_iter().flatten()
}
