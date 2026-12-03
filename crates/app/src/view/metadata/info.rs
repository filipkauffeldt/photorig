use cull_core::{Action, ImageRecord};
use rune::{El, Icon, Tx, col, el, row, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::super::marks::{grouped_thousands, label_dot, rating_stars, tag_square};
use super::histogram::histogram_row;
use crate::metadata::{Shared, shared};
use crate::shooting_info::{ShootingInfo, camera_clock_note, taken_text};
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

static PLAY: Icon = Icon {
    name: "play",
    view: 16.0,
    body: r#"<path d="M5 3L13 8L5 13V3Z" fill="currentColor"/>"#,
};

pub(super) fn info_rows(state: &State) -> El {
    let selected: Vec<&ImageRecord> = state
        .selected_indices()
        .into_iter()
        .filter_map(|index| state.records.get(index))
        .collect();
    let infos: Vec<ShootingInfo> = selected
        .iter()
        .map(|record| {
            state
                .shooting_info
                .get(&record.id)
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    col()
        .key("info")
        .w_full()
        .gap(space::S)
        .child(info_row("File", file_value(state, &selected)))
        .child(info_row("Size", shared_value(&infos, size_text)))
        .child(info_row("Taken", taken_value(&selected)))
        .children(camera_clock_row(&selected, &infos))
        .child(info_row(
            "Camera",
            shared_value(&infos, |info| info.camera.clone().unwrap_or_default()),
        ))
        .child(info_row(
            "Lens",
            shared_value(&infos, |info| {
                info.shooting.lens.clone().unwrap_or_default()
            }),
        ))
        .child(info_row(
            "Exposure",
            shared_value(&infos, |info| info.shooting.exposure_summary()),
        ))
        .child(info_row(
            "Focal",
            shared_value(&infos, |info| info.shooting.focal_length_summary()),
        ))
        .child(info_row("Rating", marks_value(&selected)))
        .children(histogram_row(state))
        .children(voice_memo_row(state))
}

fn voice_memo_row(state: &State) -> Option<El> {
    let memo = state
        .voice_memo_of_focused_photo()
        .filter(|_| !state.has_several_selected())?;
    let (glyph, label) = match state.voice_memos.is_playing(&memo) {
        true => (&icons::STOP, "Stop voice memo"),
        false => (&PLAY, "Play voice memo"),
    };
    let button = IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(label)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::PlayVoiceMemo, transaction);
        })
        .build(kit())
        .key("play-memo");
    let controls = row().gap(space::S).center_y().child(button);
    Some(info_row("Memo", controls))
}

pub(super) fn selection_count(state: &State) -> El {
    let count = format!("{} selected", grouped_thousands(state.selection.len()));
    col()
        .key("info")
        .w_full()
        .child(info_row("File", value_text(count)))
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

fn value_text(value: String) -> El {
    let shown = match value.is_empty() {
        true => "—".to_owned(),
        false => value,
    };
    text(shown)
        .font(type_::MONO)
        .color(colors().text)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
}

fn differs_text() -> El {
    text("Differs").font(type_::SECONDARY).color(colors().dim)
}

fn shared_value(infos: &[ShootingInfo], value_of: impl Fn(&ShootingInfo) -> String) -> El {
    match shared(infos.iter().map(value_of)) {
        Shared::Same(value) => value_text(value),
        Shared::Differs => differs_text(),
    }
}

fn file_value(state: &State, selected: &[&ImageRecord]) -> El {
    match selected.len() {
        1 => value_text(state.image_name(state.cursor)),
        count => value_text(format!("{count} selected")),
    }
}

fn size_text(info: &ShootingInfo) -> String {
    info.size
        .map(|(width, height)| format!("{width} × {height}"))
        .unwrap_or_default()
}

fn taken_value(selected: &[&ImageRecord]) -> El {
    let times: Vec<_> = selected
        .iter()
        .filter_map(|record| record.capture_time)
        .collect();
    let range = match (times.iter().min(), times.iter().max()) {
        (Some(first), Some(last)) if first != last => {
            taken_range(&taken_text(*first), &taken_text(*last))
        }
        (Some(first), _) => taken_text(*first),
        (None, _) => String::new(),
    };
    value_text(range)
}

fn camera_clock_row(selected: &[&ImageRecord], infos: &[ShootingInfo]) -> Option<El> {
    let ([record], [info]) = (selected, infos) else {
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

fn marks_value(selected: &[&ImageRecord]) -> El {
    let marks = shared(
        selected
            .iter()
            .map(|record| Some((record.rating, record.label, record.tagged))),
    );
    match marks {
        Shared::Same(Some((rating, label, tagged))) => row()
            .gap(space::M)
            .center_y()
            .child(rating_stars(rating.0))
            .children(label.map(label_dot))
            .child(tag_square(tagged)),
        Shared::Same(None) => value_text(String::new()),
        Shared::Differs => differs_text(),
    }
}
