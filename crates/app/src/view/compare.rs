use photorig_core::ImageRecord;
use rune::{Color, El, Tx, col, el, row, spacer, text};

use super::crop::crop_window;
use super::marks::{label_dot, rating_stars, tag_flag_beside_the_rating};
use super::name_cut::cut_to;
use super::no_picture;
use super::peaking::peaking_overlay;
use super::photo_name::photo_accessible_name;
use super::picture::{fitted_size, shown_aspect};
use super::single::{detail_layer, layered_picture, pan_cursor, photo_layers};
use crate::loader::ThumbnailCache;
use crate::settings::{NameKind, NameTruncation};
use crate::state::{PictureSources, QuarterTurns, Selection, State, UploadMarks, ZoomedPicture};
use crate::theme::{colors, size, space, type_};
use crate::zoom_geometry::Area;

struct PaneParts<'a> {
    pictures: PictureSources<'a>,
    upload_marks: &'a UploadMarks,
    selection: &'a Selection,
    cursor: usize,
    file_name_truncation: NameTruncation,
    zoom_is_grabbed: bool,
    display_scale: f32,
}

pub(super) fn compare_view(state: &State, display_scale: f32) -> El {
    let pane_size = state.compare_pane_size();
    let parts = PaneParts {
        pictures: state.picture_sources(),
        upload_marks: &state.uploads.marks,
        selection: state.browsing.selection(),
        cursor: state.browsing.cursor(),
        file_name_truncation: state.settings.general.truncation_of(NameKind::File),
        zoom_is_grabbed: state.browsing.zoom_is_grabbed(),
        display_scale,
    };
    row()
        .key("compare")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(size::SHEET_PAD)
        .py(space::L)
        .gap(size::GAP_X)
        .on_layout_tx(State::resize_stage)
        .on_wheel(State::wheel_over_compare)
        .children(
            state
                .browsing
                .compare_panes()
                .iter()
                .enumerate()
                .filter_map(|(position, &index)| {
                    let record = parts.pictures.photos.record(index)?;
                    let zoomed = state.zoomed_pane_picture(position, display_scale);
                    Some(pane(&parts, index, record, pane_size, zoomed))
                }),
        )
}

fn pane(
    parts: &PaneParts,
    index: usize,
    record: &ImageRecord,
    [width, height]: [f32; 2],
    zoomed: Option<ZoomedPicture>,
) -> El {
    let active = index == parts.cursor;
    let outline = if active {
        colors().text
    } else {
        Color::TRANSPARENT
    };
    let is_zoomed = zoomed.is_some();
    let has_a_spoken_state = parts.pictures.photos.is_video(index)
        || (!is_zoomed && parts.pictures.has_nothing_to_show_of(index));
    let state = has_a_spoken_state.then(|| no_picture::spoken_state(parts.pictures, index));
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
                    .child(zoomed_pane_picture(
                        parts.pictures.thumbnails,
                        parts.pictures.photos.turns_of(index),
                        index,
                        zoomed,
                    )),
            ),
        None => stage.child(fitted_pane_picture(
            parts.pictures,
            index,
            [width, height],
            outline,
            parts.display_scale,
        )),
    };
    let pane = col()
        .key(format!("pane{index}"))
        .w(width)
        .gap(size::CAPTION_GAP)
        .hover_group()
        .child(stage)
        .child(pane_caption(
            parts.pictures.photos.image_name(index),
            parts.file_name_truncation,
            index,
            record,
            active,
        ))
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_double_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_single_view();
        })
        .label(photo_accessible_name(
            record,
            parts.upload_marks,
            state,
            false,
        ))
        .a11y_selected(parts.selection.contains(index));
    match is_zoomed {
        true => pane
            .on_drag(State::drag_zoomed_picture)
            .cursor(pan_cursor(parts.zoom_is_grabbed)),
        false => pane.drag_out(move |state: &State| state.drag_out_of_photo(index)),
    }
}

fn fitted_pane_picture(
    pictures: PictureSources,
    index: usize,
    [width, height]: [f32; 2],
    outline: Color,
    display_scale: f32,
) -> El {
    let in_the_pane = Area {
        origin: [0.0, 0.0],
        size: [width, height],
    };
    let cropped = pictures.framed_crop_of(index, in_the_pane);
    let (photo_width, photo_height) = fitted_size(shown_aspect(pictures, index), width, height);
    let area = el().size(photo_width, photo_height);
    let picture = match cropped {
        _ if pictures.has_nothing_to_show_of(index) => area.child(no_picture::placeholder(
            pictures,
            index,
            photo_width,
            photo_height,
            format!("pane-unreadable{index}"),
        )),
        Some(framed) => {
            let window = crop_window(framed, format!("pane-crop{index}"), |size| {
                photo_layers(pictures, index, el(), size, display_scale)
            });
            el().size(framed.frame.size[0], framed.frame.size[1])
                .child(window)
        }
        None => photo_layers(
            pictures,
            index,
            area,
            [photo_width, photo_height],
            display_scale,
        ),
    };
    picture
        .radius(size::IMAGE_RADIUS)
        .outline(size::OUTLINE, size::OUTLINE_OFFSET, outline)
}

fn zoomed_pane_picture(
    thumbnails: &ThumbnailCache,
    turns: QuarterTurns,
    index: usize,
    zoomed: ZoomedPicture,
) -> El {
    let ([left, top], [width, height]) = (zoomed.origin, zoomed.size);
    let area = el()
        .key(format!("zoomed-pane{index}"))
        .absolute(left, top)
        .size(width, height);
    let detail = zoomed
        .detail
        .map(|detail| detail_layer(index, turns, &detail, [width, height]));
    layered_picture(
        thumbnails,
        turns,
        index,
        &zoomed.texture,
        area,
        width,
        height,
    )
    .children(peaking_overlay(zoomed.marks, index, turns, width, height))
    .children(detail)
}

fn pane_caption(
    name: String,
    truncation: NameTruncation,
    index: usize,
    record: &ImageRecord,
    active: bool,
) -> El {
    let ink = if active { colors().text } else { colors().dim };
    row()
        .w_full()
        .h(size::CAPTION)
        .gap(space::S)
        .center_y()
        .child(cut_to(
            text(name)
                .key(format!("pane-name{index}"))
                .font(type_::MONO)
                .color(ink),
            truncation,
        ))
        .child(spacer())
        .children(rating_stars(record.rating))
        .children(record.label.map(label_dot))
        .children(
            tag_flag_beside_the_rating(record, size::FLAG)
                .map(|flag| flag.key(format!("pane-tag{index}"))),
        )
}
