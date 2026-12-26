use std::borrow::Cow;

use photorig_core::{Action, ImageRecord};
use rune::{El, Icon, Tx, col, el, row, text};
use rune_kit::{IconButton, IconButtonVariant, Switch};
use rune_theme_opencode::icons;

use super::super::marks::grouped_thousands;
use super::super::name_cut::cut_to;
use super::InspectorParts;
use super::histogram::{histogram_area, histogram_row};
use super::info_sample::sample_photo;
use super::marks_row::{Marks, marks_row, marks_width};
use crate::histogram::Histogram;
use crate::info_rows::InfoRow;
use crate::library;
use crate::metadata::{Shared, shared};
use crate::shooting_info::{ShootingInfo, camera_clock_note, taken_text};
use crate::state::{Photos, State, voice_memo_of_focused_photo};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::stops::switch_stop;

static PLAY: Icon = Icon {
    name: "play",
    view: 16.0,
    body: r#"<path d="M5 3L13 8L5 13V3Z" fill="currentColor"/>"#,
};

pub(super) struct Described<'state> {
    pub(super) records: Vec<Cow<'state, ImageRecord>>,
    pub(super) infos: Vec<ShootingInfo>,
    pub(super) taken: String,
    pub(super) histogram: Option<Cow<'state, Histogram>>,
}

enum RowValue<'described> {
    Text(String),
    FileName(String),
    Differs,
    NotSummarized,
    Marks(Shared<Option<Marks>>),
    Histogram(Option<&'described Histogram>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Inspector,
    Preview { struck: bool },
}

pub(super) fn info_rows(parts: &InspectorParts) -> El {
    let described = selection_described(parts);
    col()
        .key("info")
        .w_full()
        .gap(space::S)
        .children(
            (parts.hidden_info_rows.shown())
                .flat_map(|shown| inspector_lines(shown, &described, parts)),
        )
        .children(voice_memo_row(parts))
}

pub(in crate::view) fn info_preview(state: &State) -> El {
    let parts = InspectorParts::of(state);
    let described = cursor_described(&parts).unwrap_or_else(sample_photo);
    col()
        .key("info-preview")
        .w(size::INFO_PREVIEW)
        .px(space::L)
        .py(space::S)
        .fill(colors().raised)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::INFO_PREVIEW_RADIUS)
        .children(InfoRow::ALL.map(|shown| preview_line(shown, &described, &parts)))
}

fn preview_line(shown: InfoRow, described: &Described, parts: &InspectorParts) -> El {
    let showing = parts.hidden_info_rows.shows(shown);
    let look = Look::Preview { struck: !showing };
    let line = labelled_line(shown, value_of(shown, described), look, parts)
        .key(shown.key())
        .grow(1.0)
        .min_w(0.0)
        .inert();
    let line = match showing {
        true => line,
        false => line.opacity(size::UNCHECKED),
    };
    row()
        .w_full()
        .h(preview_line_height(shown))
        .gap(space::L)
        .center_y()
        .child(line)
        .child(row_switch(shown, showing))
}

fn preview_line_height(shown: InfoRow) -> f32 {
    match shown {
        InfoRow::Histogram => size::INFO_PREVIEW_HISTOGRAM_ROW,
        _ => size::INFO_PREVIEW_ROW,
    }
}

fn row_switch(shown: InfoRow, showing: bool) -> El {
    let switch = Switch::new(showing).label(shown.name()).hide_label();
    let toggle = move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_info_row(shown);
    };
    switch_stop(&format!("{}-switch", shown.key()), switch, toggle)
}

fn inspector_lines(shown: InfoRow, described: &Described, parts: &InspectorParts) -> Vec<El> {
    match shown {
        InfoRow::Histogram if parts.browsing.has_several_selected() => {
            let unsummarized = RowValue::NotSummarized;
            vec![labelled_line(shown, unsummarized, Look::Inspector, parts).key(shown.key())]
        }
        InfoRow::Histogram => {
            histogram_row(parts.photos, parts.browsing, described.histogram.as_deref())
                .map(|histogram| el().key(shown.key()).w_full().child(histogram))
                .into_iter()
                .collect()
        }
        InfoRow::Taken => [labelled_inspector_line(shown, described, parts)]
            .into_iter()
            .chain(camera_clock_row(described))
            .collect(),
        _ => vec![labelled_inspector_line(shown, described, parts)],
    }
}

fn labelled_inspector_line(shown: InfoRow, described: &Described, parts: &InspectorParts) -> El {
    labelled_line(shown, value_of(shown, described), Look::Inspector, parts).key(shown.key())
}

fn labelled_line(shown: InfoRow, value: RowValue, look: Look, parts: &InspectorParts) -> El {
    info_row(shown.name(), value_el(value, look, parts))
}

fn value_of<'described>(shown: InfoRow, described: &'described Described) -> RowValue<'described> {
    let infos = &described.infos;
    match shown {
        InfoRow::File => file_value(&described.records),
        InfoRow::Size => shared_value(infos, size_text),
        InfoRow::Taken => RowValue::Text(described.taken.clone()),
        InfoRow::Camera => shared_value(infos, |info| info.camera.clone().unwrap_or_default()),
        InfoRow::Lens => shared_value(infos, |info| info.shooting.lens.clone().unwrap_or_default()),
        InfoRow::Exposure => shared_value(infos, |info| info.shooting.exposure_summary()),
        InfoRow::Focal => shared_value(infos, |info| info.shooting.focal_length_summary()),
        InfoRow::Rating => marks_value(&described.records),
        InfoRow::Histogram => RowValue::Histogram(described.histogram.as_deref()),
    }
}

fn value_el(value: RowValue, look: Look, parts: &InspectorParts) -> El {
    let struck = look == Look::Preview { struck: true };
    match value {
        RowValue::Text(shown) => value_line(shown, struck).truncate(),
        RowValue::FileName(name) => cut_to(
            value_line(name, struck).key("inspector-file-name"),
            parts.file_name_truncation,
        ),
        RowValue::Differs => dash("Differs", struck),
        RowValue::NotSummarized => dash("Not summarized", false),
        RowValue::Marks(marks) => {
            let hovered = match look {
                Look::Inspector => parts.inspector.hovered_star(),
                Look::Preview { .. } => None,
            };
            let line = strike_line().w(marks_width());
            crossed_if(marks_row(marks, hovered), line, struck)
        }
        RowValue::Histogram(histogram) => crossed_if(
            histogram_area(histogram, size::INFO_PREVIEW_HISTOGRAM)
                .grow(1.0)
                .min_w(0.0),
            strike_line().w_full(),
            struck,
        ),
    }
}

fn struck_if(shown: El, length: usize, struck: bool) -> El {
    match struck {
        true => shown.strike(0, length, Some(colors().muted)),
        false => shown,
    }
}

fn crossed_if(shown: El, line: El, struck: bool) -> El {
    if !struck {
        return shown;
    }
    let across_the_middle = row()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center_y()
        .child(line);
    row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .child(shown)
        .child(across_the_middle)
}

fn strike_line() -> El {
    el().h(size::HAIRLINE).fill(colors().muted)
}

fn selection_described<'a>(parts: &InspectorParts<'a>) -> Described<'a> {
    let records: Vec<&'a ImageRecord> = parts
        .browsing
        .action_targets()
        .into_iter()
        .filter_map(|index| parts.photos.record(index))
        .collect();
    let histogram = match parts.browsing.has_several_selected() {
        true => None,
        false => {
            let photo = parts
                .photos
                .record(parts.browsing.cursor())
                .map(|record| record.id);
            photo.and_then(|photo| parts.histograms.of_photo(photo))
        }
    };
    described(parts.photos, records, histogram)
}

fn cursor_described<'a>(parts: &InspectorParts<'a>) -> Option<Described<'a>> {
    let record = parts.photos.record(parts.browsing.cursor())?;
    let histogram = parts.histograms.of_photo(record.id);
    Some(described(parts.photos, vec![record], histogram))
}

fn described<'state>(
    photos: &'state Photos,
    records: Vec<&'state ImageRecord>,
    histogram: Option<&'state Histogram>,
) -> Described<'state> {
    let infos = (records.iter())
        .map(|record| {
            (photos.shooting_info_of(record.id))
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    Described {
        taken: taken_of(&records),
        records: records.into_iter().map(Cow::Borrowed).collect(),
        infos,
        histogram: histogram.map(Cow::Borrowed),
    }
}

fn voice_memo_row(parts: &InspectorParts) -> Option<El> {
    let memo = voice_memo_of_focused_photo(parts.photos, parts.browsing)
        .filter(|_| !parts.browsing.has_several_selected())?;
    let (glyph, label) = match parts.voice_memos.is_playing(&memo) {
        true => (&icons::STOP, "Stop voice memo"),
        false => (&PLAY, "Play voice memo"),
    };
    let button = IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(label)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::PlayVoiceMemo, transaction);
        })
        .build(kit())
        .key("play-memo");
    let controls = row().gap(space::S).center_y().child(button);
    Some(info_row("Memo", controls))
}

pub(super) fn uncounted_rows(parts: &InspectorParts) -> El {
    let count = format!(
        "{} selected",
        grouped_thousands(parts.browsing.selection().len())
    );
    let lines = parts.hidden_info_rows.shown().map(|shown| {
        let value = match shown {
            InfoRow::File => RowValue::Text(count.clone()),
            _ => RowValue::NotSummarized,
        };
        labelled_line(shown, value, Look::Inspector, parts).key(shown.key())
    });
    col().key("info").w_full().gap(space::S).children(lines)
}

fn info_row(name: &'static str, value: El) -> El {
    row()
        .w_full()
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::KV_KEY)
                .child(text(name).font(type_::SECONDARY).color(colors().dim)),
        )
        .child(value)
}

fn value_line(value: String, struck: bool) -> El {
    let shown = match value.is_empty() {
        true => "—".to_owned(),
        false => value,
    };
    let length = shown.len();
    let line = text(shown)
        .font(type_::MONO)
        .color(colors().text)
        .grow(1.0)
        .min_w(0.0);
    struck_if(line, length, struck)
}

fn dash(meaning: &'static str, struck: bool) -> El {
    const DASH: &str = "–";
    let note = text(DASH)
        .label(meaning)
        .font(type_::SECONDARY)
        .color(colors().dim);
    struck_if(note, DASH.len(), struck)
}

fn shared_value(
    infos: &[ShootingInfo],
    value_of: impl Fn(&ShootingInfo) -> String,
) -> RowValue<'static> {
    match shared(infos.iter().map(value_of)) {
        Shared::Same(value) => RowValue::Text(value),
        Shared::Differs => RowValue::Differs,
    }
}

fn file_value(records: &[Cow<ImageRecord>]) -> RowValue<'static> {
    match records {
        [record] => RowValue::FileName(library::file_name(&record.path)),
        several => RowValue::Text(format!("{} selected", several.len())),
    }
}

fn size_text(info: &ShootingInfo) -> String {
    info.size
        .map(|(width, height)| format!("{width} × {height}"))
        .unwrap_or_default()
}

fn taken_of(records: &[&ImageRecord]) -> String {
    let times: Vec<_> = records
        .iter()
        .filter_map(|record| record.capture_time)
        .collect();
    match (times.iter().min(), times.iter().max()) {
        (Some(first), Some(last)) if first != last => {
            taken_range(&taken_text(*first), &taken_text(*last))
        }
        (Some(first), _) => taken_text(*first),
        (None, _) => String::new(),
    }
}

fn camera_clock_row(described: &Described) -> Option<El> {
    let ([record], [info]) = (described.records.as_slice(), described.infos.as_slice()) else {
        return None;
    };
    let note = camera_clock_note(record.capture_time, info.camera_time)?;
    let line = text(note).font(type_::MONO).color(colors().dim);
    Some(info_row("", line).key("camera-clock"))
}

fn taken_range(first: &str, last: &str) -> String {
    match (first.split_once(' '), last.split_once(' ')) {
        (Some((first_day, _)), Some((last_day, last_time))) if first_day == last_day => {
            format!("{first} to {last_time}")
        }
        _ => format!("{first} to {last}"),
    }
}

fn marks_value(records: &[Cow<ImageRecord>]) -> RowValue<'static> {
    match shared(records.iter().map(|record| Some(Marks::of(record)))) {
        Shared::Same(None) => RowValue::Text(String::new()),
        marks => RowValue::Marks(marks),
    }
}
