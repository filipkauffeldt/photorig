use std::borrow::Cow;

use photorig_core::ImageRecord;
use rune::{El, SurfaceFit, Tx, col, el, row, spacer, text};
use rune_kit::ScrollBar;

use super::crop::crop_window;
use super::grid::selection_outline;
use super::marks::{
    cover, crop_mark, picture_opacity, rejected_mark, speaker_mark, upload_mark_of,
};
use super::no_picture;
use super::photo_name::photo_accessible_name;
use super::picture::{ASSUMED_ASPECT, framed_aspect, turned_picture};
use super::video::video_tile;
use crate::loader::Loader;
use crate::panels::{PanelEdge, Panels};
use crate::state::{Browsing, FILMSTRIP, PictureSources, State, UploadMarks, filmstrip_frame_key};
use crate::strip_geometry::{
    FittedMarks, MarksWanted, StarsShown, StripMetrics, marks_that_fit, stars_text,
};
use crate::theme::{self, colors, size, type_};
use crate::zoom_geometry::Area;

const OVERSCAN_VIEWPORTS: f32 = 0.5;
const OVERSCAN_EDGE_VIEWPORTS: f32 = 0.25;
const FRAMES_KEPT_BESIDE_THE_REVEALED_ONE: f32 = 2.0;

struct StripParts<'a> {
    metrics: StripMetrics,
    pictures: PictureSources<'a>,
    upload_marks: &'a UploadMarks,
    loader: &'a Loader,
    browsing: &'a Browsing,
    display_scale: f32,
}

impl<'a> StripParts<'a> {
    fn of(state: &'a State) -> Self {
        Self {
            metrics: state.window.panels.filmstrip_metrics(),
            pictures: state.picture_sources(),
            upload_marks: &state.uploads.marks,
            loader: &state.loader,
            browsing: &state.browsing,
            display_scale: state.window.display_scale(),
        }
    }
}

pub(super) fn filmstrip(browsing: &Browsing, panels: &Panels) -> El {
    let length = panels.length_of(PanelEdge::Filmstrip);
    let metrics = panels.filmstrip_metrics();
    let scroller = row()
        .key(FILMSTRIP)
        .w_full()
        .h(length)
        .scroll_x()
        .scroll_margin(metrics.frame_height * FRAMES_KEPT_BESIDE_THE_REVEALED_ONE)
        .clip_rounded(0.0)
        .on_wheel(State::wheel_over_filmstrip)
        .on_layout_tx(|state: &mut State, _rect, transaction: &mut Tx| {
            state.reveal_cursor_in_filmstrip(transaction)
        })
        .child(virtual_columns_of_frames(browsing, panels));
    theme::filmstrip_scroll_bar_style()
        .fill_viewport(scroller)
        .child(filmstrip_scroll_hover_zone(room_under_the_marks(
            length, &metrics,
        )))
}

fn filmstrip_scroll_hover_zone(height: f32) -> El {
    el().key("filmstrip-scrollbar-hover")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(height)
        .scroll_bar_hover(FILMSTRIP)
}

fn room_under_the_marks(length: f32, metrics: &StripMetrics) -> f32 {
    let frame_and_marks = metrics.frame_height + metrics.marks_gap + metrics.marks_height;
    ((length - frame_and_marks) / 2.0).floor().max(0.0)
}

fn virtual_columns_of_frames(browsing: &Browsing, panels: &Panels) -> El {
    let metrics = panels.filmstrip_metrics();
    let order = browsing.order();
    let cursor_key = filmstrip_frame_key(browsing.cursor());
    row()
        .key("frames")
        .w_full()
        .h_full()
        .px(size::SHEET_PAD)
        .gap(metrics.frame_gap)
        .center_y()
        .justify_center()
        .virtual_cols(
            order.len(),
            metrics.frame_width(ASSUMED_ASPECT),
            frame_key_at,
            frame_at,
        )
        .virtual_rows_version((order.version(), metrics.frame_height.to_bits()))
        .virtual_overscan(OVERSCAN_VIEWPORTS, OVERSCAN_EDGE_VIEWPORTS)
        .on_visible_rows(|state: &mut State, positions| {
            state.show_filmstrip_positions(positions);
            false
        })
        .reveal_selected(true)
        .virtual_selected_row(Some(&cursor_key))
}

fn frame_key_at(state: &State, position: usize) -> Cow<'_, str> {
    match state.browsing.order().get(position) {
        Some(index) => filmstrip_frame_key(index).into(),
        None => format!("strip-missing{position}").into(),
    }
}

fn frame_at(state: &State, position: usize) -> El {
    let parts = StripParts::of(state);
    let frame = parts.browsing.order().get(position).and_then(|index| {
        Some(filmstrip_frame(
            &parts,
            index,
            parts.pictures.photos.record(index)?,
        ))
    });
    frame.unwrap_or_else(el)
}

fn frame_width(metrics: &StripMetrics, pictures: PictureSources, index: usize) -> f32 {
    metrics.frame_width(framed_aspect(pictures, index))
}

fn marks_under_frame(parts: &StripParts, index: usize, record: &ImageRecord) -> FittedMarks {
    let wanted = MarksWanted {
        rating: record.rating,
        label: record.label.is_some(),
        upload: parts.upload_marks.mark_of(&record.path).is_some(),
        memo: record.voice_memo.is_some(),
        crop: parts.pictures.shown_crop_of(index).is_some(),
    };
    marks_that_fit(
        &parts.metrics,
        frame_width(&parts.metrics, parts.pictures, index),
        wanted,
    )
}

fn filmstrip_frame(parts: &StripParts, index: usize, record: &ImageRecord) -> El {
    let metrics = &parts.metrics;
    let width = frame_width(metrics, parts.pictures, index);
    let fitted = marks_under_frame(parts, index, record);
    let current = index == parts.browsing.cursor();
    let picture = filmstrip_picture(parts, index, width)
        .outline(
            size::OUTLINE,
            metrics.outline_offset,
            selection_outline(parts.browsing.cursor(), parts.browsing.selection(), index),
        )
        .opacity(if current { 1.0 } else { size::STRIP_DIMMED });
    col()
        .key(filmstrip_frame_key(index))
        .w(fitted.slot_width)
        .gap(metrics.marks_gap)
        .child(row().w_full().justify_center().child(picture))
        .child(filmstrip_marks(
            metrics,
            parts.upload_marks,
            index,
            record,
            fitted,
        ))
        .drag_out(move |state: &State| state.drag_out_from_thumbnail(index))
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mods = transaction.mods();
            state.click(index, mods);
        })
        .on_secondary_press(move |state: &mut State, press, transaction: &mut Tx| {
            state.open_photo_menu(index, press, transaction);
        })
        .label(photo_accessible_name(
            record,
            parts.upload_marks,
            (parts.pictures.has_no_thumbnail_of(index) || parts.pictures.photos.is_video(index))
                .then(|| no_picture::spoken_state(parts.pictures, index)),
            parts.pictures.shown_crop_of(index).is_some(),
        ))
        .a11y_selected(parts.browsing.selection().contains(index))
}

fn filmstrip_picture(parts: &StripParts, index: usize, width: f32) -> El {
    let frame_height = parts.metrics.frame_height;
    let frame = el()
        .key(format!("strip-picture{index}"))
        .w(width)
        .h(frame_height)
        .radius(size::IMAGE_RADIUS);
    if parts.pictures.has_no_thumbnail_of(index) {
        return frame.child(no_picture::placeholder(
            parts.pictures,
            index,
            width,
            frame_height,
            format!("strip-unreadable{index}"),
        ));
    }
    let texture = parts.pictures.thumbnails.any_texture(index, parts.loader);
    if parts.pictures.photos.is_video(index) {
        let video = video_tile(
            parts.pictures,
            index,
            [width, frame_height],
            parts.display_scale,
            format!("strip-video{index}"),
            |area, _| area.child(cover().pixels_fit(&texture, SurfaceFit::Fit)),
        );
        return frame.child(video.opacity(picture_opacity(parts.pictures.photos, index)));
    }
    let turns = parts.pictures.photos.turns_of(index);
    let tile = Area {
        origin: [0.0, 0.0],
        size: [width, frame_height],
    };
    let picture = match (parts.pictures.framed_crop_of(index, tile), texture.size()) {
        (_, (0, 0)) => cover().pixels_fit(&texture, SurfaceFit::Fit),
        (Some(framed), _) => {
            let [left, top] = framed.frame.origin;
            crop_window(framed, format!("strip-crop{index}"), |[width, height]| {
                el().child(turned_picture(&texture, turns, width, height))
            })
            .absolute(left, top)
        }
        (None, _) => turned_picture(&texture, turns, width, frame_height),
    };
    frame.child(picture.opacity(picture_opacity(parts.pictures.photos, index)))
}

fn filmstrip_marks(
    metrics: &StripMetrics,
    upload_marks: &UploadMarks,
    index: usize,
    record: &ImageRecord,
    fitted: FittedMarks,
) -> El {
    let FittedMarks {
        shown,
        mark_spacing,
        ..
    } = fitted;
    let upload = upload_mark_of(upload_marks, &record.path, metrics.upload, "strip-", index)
        .filter(|_| shown.upload);
    let stars =
        stars_mark(shown.stars, metrics).map(|stars| stars.key(format!("strip-stars{index}")));
    let dot = record
        .label
        .filter(|_| shown.dot)
        .map(|label| label_dot(index, label, metrics));
    let memo = shown
        .memo
        .then(|| speaker_mark(metrics.memo).key(format!("strip-memo{index}")));
    let crop = shown
        .crop
        .then(|| crop_mark(metrics.memo).key(format!("strip-crop-mark{index}")));
    let leads_with_marks = memo.is_some() || crop.is_some() || stars.is_some();
    let leading = row()
        .gap(mark_spacing)
        .center_y()
        .children(memo)
        .children(crop)
        .children(stars);
    let trailing = row()
        .gap(mark_spacing)
        .center_y()
        .children(dot)
        .children(upload)
        .child(tag_square(index, record, metrics));
    let separation = match leads_with_marks {
        true => spacer().min_w(mark_spacing),
        false => spacer(),
    };
    row()
        .w_full()
        .h(metrics.marks_height)
        .center_y()
        .child(leading)
        .child(separation)
        .child(trailing)
}

fn stars_mark(stars: StarsShown, metrics: &StripMetrics) -> Option<El> {
    let style = type_::strip_stars(metrics.stars_font);
    match stars {
        StarsShown::Rejected => Some(rejected_mark(metrics.rejected, colors().text)),
        _ => stars_text(stars).map(|content| text(content).font(style).color(colors().text)),
    }
}

fn label_dot(index: usize, label: photorig_core::ColorLabel, metrics: &StripMetrics) -> El {
    el().key(format!("strip-dot{index}"))
        .size(metrics.dot, metrics.dot)
        .radius(metrics.dot / 2.0)
        .fill(theme::label_color(label))
}

fn tag_square(index: usize, record: &ImageRecord, metrics: &StripMetrics) -> El {
    let tag = el()
        .key(format!("tag{index}"))
        .size(metrics.tag, metrics.tag)
        .radius(size::IMAGE_RADIUS);
    match record.tagged {
        true => tag.fill(colors().text),
        false => tag.border(size::HAIRLINE, colors().line_dim),
    }
}
