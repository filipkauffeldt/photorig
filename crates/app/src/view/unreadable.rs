use rune::{El, Icon, col, icon, text};

use super::marks::cover;
use super::picture::{fitted_size, shown_aspect};
use crate::state::PictureSources;
use crate::theme::{colors, size, space, type_};

pub(super) const LABEL: &str = "Unreadable";

static UNREADABLE: Icon = Icon {
    name: "unreadable",
    view: 16.0,
    body: r#"<path d="M2.5 3.5H13.5V12.5H2.5Z" stroke-linejoin="round" stroke="currentColor"/><path d="M2.5 10.5L6 7L8.5 9.5L10.5 7.5L13.5 10.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/><path d="M3 2.5L13 13.5" stroke-linecap="round" stroke="currentColor"/>"#,
};

pub(super) fn placeholder(
    pictures: PictureSources,
    index: usize,
    frame_width: f32,
    frame_height: f32,
    key: String,
) -> El {
    let (width, height) = fitted_size(shown_aspect(pictures, index), frame_width, frame_height);
    let (label_width, label_height) = rune::text::measure(LABEL, &[], type_::SMALL, None);
    let has_room_for_label = width >= label_width + 2.0 * space::S
        && height >= size::ICON + space::XXS + label_height + 2.0 * space::S;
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
        .child(
            icon(&UNREADABLE, size::ICON)
                .key(icon_key)
                .color(colors().muted),
        )
        .children(has_room_for_label.then(|| {
            text(LABEL)
                .key(label_key)
                .font(type_::SMALL)
                .color(colors().muted)
        }));
    cover().center().child(content)
}
