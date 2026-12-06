use std::path::Path;

use cull_core::ColorLabel;
use rune::{Color, El, Icon, LoopSpec, TextStyle, Tx, el, icon, row, text};
use rune_theme_opencode::icons;

use crate::state::{State, UploadMark};
use crate::theme::{self, colors, size, type_};
pub(super) use crate::view_text::grouped_thousands;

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

pub(super) fn speaker_mark(side: f32) -> El {
    el().child(icon(&SPEAKER, side).color(colors().muted))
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
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            choose(state, transaction);
        })
}

pub(super) fn label_dot(label: ColorLabel) -> El {
    el().size(size::DOT, size::DOT)
        .radius(size::DOT / 2.0)
        .fill(theme::label_color(label))
}

pub(super) fn tag_square(tagged: bool) -> El {
    let square = el().size(size::TAG, size::TAG).radius(size::TAG_RADIUS);
    match tagged {
        true => square.fill(colors().text),
        false => square.border(size::TAG_BORDER, colors().dim),
    }
}

pub(super) static SPINNER_RING: Icon = Icon {
    name: "upload-spinner-ring",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="2" fill="none"/>"#,
};

pub(super) static SPINNER_ARC: Icon = Icon {
    name: "upload-spinner-arc",
    view: 16.0,
    body: r#"<path d="M8 2A6 6 0 0 1 14 8" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>"#,
};

pub(super) fn upload_mark(mark: UploadMark, side: f32, key_prefix: &str, index: usize) -> El {
    match mark {
        UploadMark::Sending => {
            upload_spinner(side).key(format!("{key_prefix}upload-spinner{index}"))
        }
        UploadMark::Sent => upload_arrow(side, colors().text, key_prefix, index),
        UploadMark::Failed => upload_arrow(side, colors().dim, key_prefix, index),
    }
}

fn upload_arrow(side: f32, ink: Color, key_prefix: &str, index: usize) -> El {
    icon(&icons::ARROW_UP, side)
        .color(ink)
        .key(format!("{key_prefix}upload-arrow{index}"))
}

fn upload_spinner(side: f32) -> El {
    el().size(side, side)
        .child(
            icon(&SPINNER_RING, side)
                .absolute(0.0, 0.0)
                .color(colors().line_strong),
        )
        .child(
            icon(&SPINNER_ARC, side)
                .absolute(0.0, 0.0)
                .color(colors().text)
                .looping(LoopSpec::rotation(size::UPLOAD_SPINNER_TURN_SECONDS)),
        )
}

pub(super) fn upload_mark_of(
    state: &State,
    photo: &Path,
    side: f32,
    key_prefix: &str,
    index: usize,
) -> Option<El> {
    state
        .uploads
        .mark_of(photo)
        .map(|mark| upload_mark(mark, side, key_prefix, index))
}

pub(super) fn rating_stars(rating: u8) -> El {
    let stars = |count: u8, ink| {
        text("★".repeat(usize::from(count)))
            .font(type_::STARS)
            .color(ink)
    };
    row().child(stars(rating, colors().muted)).child(stars(
        MOST_STARS.saturating_sub(rating),
        colors().line_strong,
    ))
}

pub(super) fn earned_stars(rating: u8, style: TextStyle) -> Option<El> {
    (rating > 0).then(|| {
        text("★".repeat(usize::from(rating)))
            .font(style)
            .color(colors().text)
    })
}
