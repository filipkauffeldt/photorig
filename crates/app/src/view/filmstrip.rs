use photorig_core::ImageRecord;
use rune::{El, SurfaceFit, Tx, col, el, row, spacer, text};

use super::crop::crop_outline;
use super::grid::selection_outline;
use super::marks::{cover, speaker_mark, upload_mark_of};
use super::picture::{shown_aspect, turned_picture};
use crate::loader::Loader;
use crate::settings::PanelEdge;
use crate::state::{Browsing, PictureSources, State, Uploads};
use crate::strip_geometry::{
    FittedMarks, MarksWanted, StarsShown, StripMetrics, marks_that_fit, stars_text,
};
use crate::theme::{self, colors, size, type_};

struct StripParts<'a> {
    metrics: StripMetrics,
    pictures: PictureSources<'a>,
    uploads: &'a Uploads,
    loader: &'a Loader,
    browsing: &'a Browsing,
    stage_width: f32,
    show_crop: bool,
}

pub(super) fn filmstrip(state: &State) -> El {
    let parts = StripParts {
        metrics: state.filmstrip_metrics(),
        pictures: state.picture_sources(),
        uploads: &state.uploads,
        loader: &state.loader,
        browsing: &state.browsing,
        stage_width: state.window.stage_size()[0],
        show_crop: state.settings.general.show_crop,
    };
    row()
        .key("filmstrip")
        .w_full()
        .h(state.panel_length(PanelEdge::Filmstrip))
        .px(size::SHEET_PAD)
        .gap(parts.metrics.frame_gap)
        .center_y()
        .justify_center()
        .clip_rounded(0.0)
        .on_wheel(State::wheel_through_photos)
        .children(filmstrip_window(&parts).into_iter().filter_map(|index| {
            Some(filmstrip_frame(
                &parts,
                index,
                parts.pictures.photos.record(index)?,
            ))
        }))
}

fn frame_width(metrics: &StripMetrics, pictures: PictureSources, index: usize) -> f32 {
    metrics.frame_width(shown_aspect(pictures, index))
}

fn marks_under_frame(parts: &StripParts, index: usize, record: &ImageRecord) -> FittedMarks {
    let wanted = MarksWanted {
        rating: record.rating.0,
        label: record.label.is_some(),
        upload: parts.uploads.mark_of(&record.path).is_some(),
        memo: record.voice_memo.is_some(),
    };
    marks_that_fit(
        &parts.metrics,
        frame_width(&parts.metrics, parts.pictures, index),
        wanted,
    )
}

fn filmstrip_window(parts: &StripParts) -> Vec<usize> {
    let order = parts.browsing.order();
    let Some(current) = order.position_of(parts.browsing.cursor()) else {
        return Vec::new();
    };
    let room = parts.stage_width - 2.0 * size::SHEET_PAD;
    let width_at = |position: usize| {
        let index = order.get(position)?;
        let record = parts.pictures.photos.record(index)?;
        let slot = marks_under_frame(parts, index, record).slot_width;
        Some(slot + parts.metrics.frame_gap)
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
    order.visible()[first..end].to_vec()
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
        .key(format!("s{index}"))
        .w(fitted.slot_width)
        .gap(metrics.marks_gap)
        .child(row().w_full().justify_center().child(picture))
        .child(filmstrip_marks(
            metrics,
            parts.uploads,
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
}

fn filmstrip_picture(parts: &StripParts, index: usize, width: f32) -> El {
    let frame_height = parts.metrics.frame_height;
    let frame = el()
        .key(format!("strip-picture{index}"))
        .w(width)
        .h(frame_height)
        .radius(size::IMAGE_RADIUS);
    let texture = parts.pictures.thumbnails.any_texture(index, parts.loader);
    let turns = parts.pictures.photos.turns_of(index);
    let picture = match texture.size() {
        (0, 0) => cover().pixels_fit(&texture, SurfaceFit::Fit),
        _ => turned_picture(&texture, turns, width, frame_height),
    };
    let outline = crop_outline(
        parts.show_crop,
        parts.pictures,
        index,
        width,
        frame_height,
        format!("strip-crop{index}"),
    );
    frame.child(picture).children(outline)
}

fn filmstrip_marks(
    metrics: &StripMetrics,
    uploads: &Uploads,
    index: usize,
    record: &ImageRecord,
    fitted: FittedMarks,
) -> El {
    let FittedMarks {
        shown,
        mark_spacing,
        ..
    } = fitted;
    let upload = upload_mark_of(uploads, &record.path, metrics.upload, "strip-", index)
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
    let leads_with_marks = memo.is_some() || stars.is_some();
    let leading = row()
        .gap(mark_spacing)
        .center_y()
        .children(memo)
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
    stars_text(stars).map(|content| text(content).font(style).color(colors().text))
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
        false => tag.border(size::HAIRLINE, colors().dim),
    }
}
