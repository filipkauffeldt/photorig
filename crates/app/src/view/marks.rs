use std::path::Path;

use photorig_core::{ColorLabel, ImageRecord, Rating};
use rune::{Color, El, Icon, TextStyle, Tx, el, icon, row, text};
use rune_kit::Loader;
use rune_kit::glyphs;
use rune_theme_opencode::icons;

use super::glyphs as view_glyphs;
use crate::state::{Photos, State, UploadMark, UploadMarks};
use crate::theme::{self, colors, kit, size, type_};
use crate::upload::marks_file::{KeptMark, SendAttempt};
pub(super) use crate::view_text::grouped_thousands;
use crate::view_text::local_minute;

pub(super) const MOST_STARS: u8 = 5;

pub(super) const LABELS: [ColorLabel; 5] = [
    ColorLabel::Red,
    ColorLabel::Yellow,
    ColorLabel::Green,
    ColorLabel::Blue,
    ColorLabel::Purple,
];

pub(super) static SPEAKER: Icon = Icon {
    name: "speaker",
    view: 16.0,
    body: r#"<path d="M2.5 6V10H5L8.5 13V3L5 6H2.5Z" stroke-linejoin="round" stroke="currentColor"/><path d="M11 5.75C11.65 6.35 12 7.15 12 8C12 8.85 11.65 9.65 11 10.25" stroke-linecap="round" stroke="currentColor"/><path d="M12.75 3.75C13.85 4.85 14.5 6.35 14.5 8C14.5 9.65 13.85 11.15 12.75 12.25" stroke-linecap="round" stroke="currentColor"/>"#,
};

pub(super) static CROP: Icon = Icon {
    name: "crop",
    view: 16.0,
    body: r#"<path d="M4.5 2V11.5H14" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/><path d="M2 4.5H11.5V14" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) fn speaker_mark(side: f32) -> El {
    el().child(icon(&SPEAKER, side).color(colors().muted))
}

pub(super) fn crop_mark(side: f32) -> El {
    el().child(icon(&CROP, side).color(colors().muted))
}

pub(super) fn cover() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub(super) fn mark_button(
    key: String,
    label: String,
    choose: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .h(size::MENU_SWATCH)
        .radius(size::MENU_SWATCH_RADIUS)
        .center()
        .role("button")
        .label(label)
        .hover_fill(colors().hover)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            choose(state, transaction);
        })
}

pub(super) fn label_dot(label: ColorLabel) -> El {
    el().size(size::DOT, size::DOT)
        .radius(size::DOT / 2.0)
        .fill(theme::label_color(label))
}

pub(super) fn tag_flag(tagged: bool, side: f32) -> El {
    let (glyph, ink) = match tagged {
        true => (&view_glyphs::TAGGED_FLAG, colors().text),
        false => (&view_glyphs::UNTAGGED_FLAG, colors().line_dim),
    };
    el().child(icon(glyph, side).color(ink))
}

pub(super) fn tag_flag_beside_the_rating(record: &ImageRecord, side: f32) -> Option<El> {
    let shown = record.tagged || !record.rating.is_rejected();
    shown.then(|| tag_flag(record.tagged, side))
}

pub(super) fn switch_square(switched_on: bool) -> El {
    let square = el().size(size::TAG, size::TAG).radius(size::TAG_RADIUS);
    match switched_on {
        true => square.fill(colors().text),
        false => square.border(size::TAG_BORDER, colors().line_dim),
    }
}

fn upload_mark<'a>(
    mark: UploadMark,
    sends_newest_first: impl Iterator<Item = &'a SendAttempt>,
    side: f32,
    key_prefix: &str,
    index: usize,
) -> El {
    let (glyph, key_name) = match mark {
        UploadMark::Sending => {
            return Loader::new()
                .size(side)
                .color(colors().text)
                .build(kit())
                .key(format!("{key_prefix}upload-spinner{index}"));
        }
        UploadMark::Waiting => (&glyphs::CLOCK, "waiting"),
        UploadMark::Sent => (&icons::ARROW_UP, "arrow"),
        UploadMark::Failed => (&icons::CIRCLE_X, "failed"),
    };
    let mark = upload_glyph(glyph, side, key_prefix, key_name, index);
    sends_newest_first.fold(mark, with_send_in_its_card)
}

fn with_send_in_its_card(arrow: El, attempt: &SendAttempt) -> El {
    let outcome = match attempt.outcome {
        KeptMark::Sent => "Sent",
        KeptMark::Failed => "Failed",
    };
    let arrow = arrow.help_row(outcome);
    let Some(details) = &attempt.details else {
        return arrow;
    };
    let arrow = arrow.help_keys([local_minute(details.finished_at)]);
    match details.destination.is_empty() {
        true => arrow,
        false => arrow.help_row(details.destination.as_ref()),
    }
}

fn upload_glyph(
    glyph: &'static Icon,
    side: f32,
    key_prefix: &str,
    key_name: &str,
    index: usize,
) -> El {
    icon(glyph, side)
        .color(colors().text)
        .key(format!("{key_prefix}upload-{key_name}{index}"))
}

pub(super) fn upload_mark_of(
    upload_marks: &UploadMarks,
    photo: &Path,
    side: f32,
    key_prefix: &str,
    index: usize,
) -> Option<El> {
    let mark = upload_marks.mark_of(photo)?;
    let sends_newest_first = upload_marks.sends_newest_first(photo);
    Some(upload_mark(
        mark,
        sends_newest_first,
        side,
        key_prefix,
        index,
    ))
}

pub(super) fn picture_opacity(photos: &Photos, index: usize) -> f32 {
    let rejected = photos
        .record(index)
        .is_some_and(|record| record.rating.is_rejected());
    match rejected {
        true => size::REJECTED_DIMMED,
        false => 1.0,
    }
}

pub(super) fn rejected_mark(side: f32, ink: Color) -> El {
    el().child(icon(&view_glyphs::REJECTED_FLAG, side).color(ink))
}

pub(super) fn rating_stars(rating: Rating) -> Option<El> {
    let stars = |count: u8, ink| {
        text("★".repeat(usize::from(count)))
            .font(type_::STARS)
            .color(ink)
    };
    if rating.is_rejected() {
        return Some(rejected_mark(size::REJECTED_MARK, colors().muted));
    }
    let earned = rating.stars();
    (earned > 0).then(|| {
        row().child(stars(earned, colors().muted)).child(stars(
            MOST_STARS.saturating_sub(earned),
            colors().line_strong,
        ))
    })
}

pub(super) fn earned_stars(rating: Rating, style: TextStyle) -> Option<El> {
    if rating.is_rejected() {
        return Some(rejected_mark(size::REJECTED_MARK, colors().text));
    }
    (rating.stars() > 0).then(|| {
        text("★".repeat(usize::from(rating.stars())))
            .font(style)
            .color(colors().text)
    })
}
