use std::time::Duration;

use rune::{El, Icon, col, icon, text};

use super::marks::cover;
use super::picture::{fitted_size, shown_aspect};
use crate::state::PictureSources;
use crate::theme::{colors, size, space, type_};

const UNREADABLE_LABEL: &str = "Unreadable";

static UNREADABLE: Icon = Icon {
    name: "unreadable",
    view: 16.0,
    body: r#"<path d="M2.5 3.5H13.5V12.5H2.5Z" stroke-linejoin="round" stroke="currentColor"/><path d="M2.5 10.5L6 7L8.5 9.5L10.5 7.5L13.5 10.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/><path d="M3 2.5L13 13.5" stroke-linecap="round" stroke="currentColor"/>"#,
};

static VIDEO: Icon = Icon {
    name: "video",
    view: 16.0,
    body: r#"<path d="M2.5 4H10.5V12H2.5Z" stroke-linejoin="round" stroke="currentColor"/><path d="M10.5 7L13.5 5V11L10.5 9" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) fn spoken_state(pictures: PictureSources, index: usize) -> &'static str {
    match pictures.photos.is_video(index) {
        true => "video",
        false => UNREADABLE_LABEL,
    }
}

pub(super) fn placeholder(
    pictures: PictureSources,
    index: usize,
    frame_width: f32,
    frame_height: f32,
    key: String,
) -> El {
    let (width, height) = fitted_size(shown_aspect(pictures, index), frame_width, frame_height);
    let (glyph, labels) = match pictures.photos.is_video(index) {
        true => (&VIDEO, video_labels(pictures, index)),
        false => (&UNREADABLE, vec![UNREADABLE_LABEL.to_owned()]),
    };
    let label = labels.into_iter().find(|label| fits(label, width, height));
    let icon_key = format!("{key}-icon");
    let label_key = format!("{key}-label");
    let content = col()
        .key(key)
        .size(width, height)
        .fill(colors().raised)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::PLACEHOLDER_RADIUS)
        .center()
        .gap(space::XXS)
        .child(icon(glyph, size::ICON).key(icon_key).color(colors().muted))
        .children(label.map(|label| {
            text(label)
                .key(label_key)
                .font(type_::SMALL)
                .color(colors().muted)
        }));
    cover().center().child(content)
}

// The fullest first: the tile takes the first that fits.
fn video_labels(pictures: PictureSources, index: usize) -> Vec<String> {
    // Asking for the thumbnail of a video is what reads its length.
    pictures.thumbnails.any_texture(index, pictures.loader);
    let Some(record) = pictures.photos.record(index) else {
        return Vec::new();
    };
    let file_type = photorig_meta::extension_of(&record.path).to_uppercase();
    match pictures.loader.video_length(index) {
        Some(length) => vec![format!("{file_type} · {}", clock_text(length)), file_type],
        None => vec![file_type],
    }
}

fn clock_text(length: Duration) -> String {
    let seconds = length.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

fn fits(label: &str, width: f32, height: f32) -> bool {
    let (label_width, label_height) = rune::text::measure(label, &[], type_::SMALL, None);
    width >= label_width + 2.0 * space::S
        && height >= size::ICON + space::XXS + label_height + 2.0 * space::S
}
