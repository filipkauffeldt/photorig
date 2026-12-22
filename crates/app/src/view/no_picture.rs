use std::time::Duration;

use rune::{El, Icon, col, icon, text};

use super::marks::cover;
use super::picture::{fitted_size, shown_aspect};
use crate::state::PictureSources;
use crate::theme::{colors, size, space, type_};

const UNREADABLE_LABEL: &str = "Unreadable";
const HDR_PQ_LABEL: &str = "HDR PQ";

static PICTURE: Icon = Icon {
    name: "picture",
    view: 16.0,
    body: r#"<path d="M2.5 3.5H13.5V12.5H2.5Z" stroke-linejoin="round" stroke="currentColor"/><path d="M2.5 10.5L6 7L8.5 9.5L10.5 7.5L13.5 10.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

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

enum Tile {
    Video,
    Heif,
    HevcRaw,
    Unreadable,
}

fn tile_of(pictures: PictureSources, index: usize) -> Tile {
    match () {
        () if pictures.photos.is_video(index) => Tile::Video,
        () if is_damaged(pictures, index) => Tile::Unreadable,
        () if pictures.photos.is_heif(index) => Tile::Heif,
        () if pictures.loader.is_hevc_picture(index) => Tile::HevcRaw,
        () => Tile::Unreadable,
    }
}

// An HEVC picture cannot be read either, and is not damaged for that.
fn is_damaged(pictures: PictureSources, index: usize) -> bool {
    pictures.loader.is_unreadable(index) && !pictures.loader.is_hevc_picture(index)
}

pub(super) fn spoken_state(pictures: PictureSources, index: usize) -> &'static str {
    match tile_of(pictures, index) {
        Tile::Video => "video",
        Tile::Heif => "HEIF",
        Tile::HevcRaw => HDR_PQ_LABEL,
        Tile::Unreadable => UNREADABLE_LABEL,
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
    let (glyph, labels) = match tile_of(pictures, index) {
        Tile::Video => (&VIDEO, video_labels(pictures, index)),
        Tile::Heif => (
            &PICTURE,
            file_type_of(pictures, index).into_iter().collect(),
        ),
        Tile::HevcRaw => (&PICTURE, hdr_pq_labels(pictures, index)),
        Tile::Unreadable => (&UNREADABLE, vec![UNREADABLE_LABEL.to_owned()]),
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
    let Some(file_type) = file_type_of(pictures, index) else {
        return Vec::new();
    };
    match pictures.loader.video_length(index) {
        Some(length) => vec![format!("{file_type} · {}", clock_text(length)), file_type],
        None => vec![file_type],
    }
}

fn hdr_pq_labels(pictures: PictureSources, index: usize) -> Vec<String> {
    let with_file_type =
        file_type_of(pictures, index).map(|file_type| format!("{file_type} · {HDR_PQ_LABEL}"));
    with_file_type
        .into_iter()
        .chain([HDR_PQ_LABEL.to_owned()])
        .collect()
}

fn file_type_of(pictures: PictureSources, index: usize) -> Option<String> {
    let record = pictures.photos.record(index)?;
    Some(photorig_meta::extension_of(&record.path).to_uppercase())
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
