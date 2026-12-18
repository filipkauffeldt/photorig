use photorig_core::ImageRecord;
use rune::{El, SurfaceFit, Tx, col, el, row, spacer, text};

use super::crop::crop_outline;
use super::grid::selection_outline;
use super::marks::{cover, speaker_mark, upload_mark_of};
use super::picture::{PictureSources, shown_aspect, turned_picture};
use crate::settings::PanelEdge;
use crate::state::State;
use crate::strip_geometry::{
    FittedMarks, MarksWanted, StarsShown, StripMetrics, marks_that_fit, stars_text,
};
use crate::theme::{self, colors, size, type_};

pub(super) fn filmstrip(state: &State) -> El {
    let metrics = state.filmstrip_metrics();
    row()
        .key("filmstrip")
        .w_full()
        .h(state.panel_length(PanelEdge::Filmstrip))
        .px(size::SHEET_PAD)
        .gap(metrics.frame_gap)
        .center_y()
        .justify_center()
        .clip_rounded(0.0)
        .on_wheel(State::wheel_through_photos)
        .children(
            filmstrip_window(state, &metrics)
                .into_iter()
                .filter_map(|index| {
                    Some(filmstrip_frame(
                        state,
                        &metrics,
                        index,
                        state.photos.record(index)?,
                    ))
                }),
        )
}

fn frame_width(state: &State, metrics: &StripMetrics, index: usize) -> f32 {
    metrics.frame_width(shown_aspect(state, index))
}

fn marks_under_frame(
    state: &State,
    metrics: &StripMetrics,
    index: usize,
    record: &ImageRecord,
) -> FittedMarks {
    let wanted = MarksWanted {
        rating: record.rating.0,
        label: record.label.is_some(),
        upload: state.uploads.mark_of(&record.path).is_some(),
        memo: record.voice_memo.is_some(),
    };
    marks_that_fit(metrics, frame_width(state, metrics, index), wanted)
}

fn filmstrip_window(state: &State, metrics: &StripMetrics) -> Vec<usize> {
    let Some(current) = state.browsing.order().position_of(state.browsing.cursor()) else {
        return Vec::new();
    };
    let room = state.window.stage_size()[0] - 2.0 * size::SHEET_PAD;
    let width_at = |position: usize| {
        let index = state.browsing.order().get(position)?;
        let record = state.photos.record(index)?;
        let slot = marks_under_frame(state, metrics, index, record).slot_width;
        Some(slot + metrics.frame_gap)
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
    state.browsing.order().visible()[first..end].to_vec()
}

fn filmstrip_frame(
    state: &State,
    metrics: &StripMetrics,
    index: usize,
    record: &ImageRecord,
) -> El {
    let width = frame_width(state, metrics, index);
    let fitted = marks_under_frame(state, metrics, index, record);
    let current = index == state.browsing.cursor();
    let picture = filmstrip_picture(state, metrics, index, width)
        .outline(
            size::OUTLINE,
            metrics.outline_offset,
            selection_outline(state.browsing.cursor(), state.browsing.selection(), index),
        )
        .opacity(if current { 1.0 } else { size::STRIP_DIMMED });
    col()
        .key(format!("s{index}"))
        .w(fitted.slot_width)
        .gap(metrics.marks_gap)
        .child(row().w_full().justify_center().child(picture))
        .child(filmstrip_marks(state, metrics, index, record, fitted))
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

fn filmstrip_picture(state: &State, metrics: &StripMetrics, index: usize, width: f32) -> El {
    let frame_height = metrics.frame_height;
    let frame = el()
        .key(format!("strip-picture{index}"))
        .w(width)
        .h(frame_height)
        .radius(size::IMAGE_RADIUS);
    let texture = state.thumbnails.any_texture(index, &state.loader);
    let turns = state.photos.turns_of(index);
    let picture = match texture.size() {
        (0, 0) => cover().pixels_fit(&texture, SurfaceFit::Fit),
        _ => turned_picture(&texture, turns, width, frame_height),
    };
    let outline = crop_outline(
        state.settings.general.show_crop,
        PictureSources::of(state),
        index,
        width,
        frame_height,
        format!("strip-crop{index}"),
    );
    frame.child(picture).children(outline)
}

fn filmstrip_marks(
    state: &State,
    metrics: &StripMetrics,
    index: usize,
    record: &ImageRecord,
    fitted: FittedMarks,
) -> El {
    let FittedMarks {
        shown,
        mark_spacing,
        ..
    } = fitted;
    let upload = upload_mark_of(
        &state.uploads,
        &record.path,
        metrics.upload,
        "strip-",
        index,
    )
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
