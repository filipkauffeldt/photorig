use cull_core::{Action, ColorLabel};
use rune::{El, Tx, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl};
use rune_theme_opencode::icons;

use super::marks::{grouped_thousands, label_dot, shortcut_chip};
use crate::state::State;
use crate::theme::{self, colors, kit, size, space, type_};

pub(super) fn sheet_header(state: &State) -> El {
    row()
        .key("header")
        .w_full()
        .h(size::HEADER)
        .px(size::SHEET_PAD)
        .gap(space::L)
        .center_y()
        .children(breadcrumb(state))
        .child(spacer())
        .child(filter_pill("All", true))
        .child(filter_pill("Tagged", false))
        .child(filter_pill("★ 3+", false))
        .child(label_filter_pill())
        .child(filter_pill("Capture time", false))
        .child(view_switcher(state))
}

fn breadcrumb(state: &State) -> [El; 3] {
    [
        text("Library").font(type_::CRUMB).color(colors().muted),
        text("/").font(type_::CRUMB).color(colors().dim),
        text(state.folder.name.clone())
            .font(type_::CRUMB)
            .color(colors().text)
            .truncate(),
    ]
}

fn filter_pill(label: &'static str, active: bool) -> El {
    let ink = if active {
        colors().text
    } else {
        colors().muted
    };
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .pressed(active)
        .label_with(move |style, _| text(label).font(style).color(ink))
        .build(kit())
}

fn label_filter_pill() -> El {
    Button::new("Labels")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label_with(|_, _| {
            row()
                .gap(space::S)
                .center_y()
                .children([ColorLabel::Red, ColorLabel::Yellow, ColorLabel::Green].map(label_dot))
        })
        .build(kit())
}

fn view_switcher(state: &State) -> El {
    let selected = usize::from(state.is_single_view());
    SegmentedControl::new(&["Grid", "Single", "Compare"], Some(selected))
        .label("View")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            let action = match picked {
                0 => Action::GridView,
                1 => Action::SingleView,
                _ => Action::CompareView,
            };
            transaction.instant();
            state.apply(action, transaction);
        })
        .build(theme::segmented_kit())
}

pub(super) fn sheet_footer(state: &State) -> El {
    let footer = row()
        .key("footer")
        .w_full()
        .h(size::FOOTER)
        .px(size::SHEET_PAD)
        .gap(space::XL)
        .center_y()
        .child(icon(&icons::FOLDER, size::ICON).color(colors().dim))
        .child(footer_text(state.folder.display_path.clone()).truncate())
        .child(spacer());
    let footer = match state.keys.problems.is_empty() {
        true => footer,
        false => footer.child(footer_text("Keymap error".into()).color(colors().text)),
    };
    let footer = footer.child(photo_counts(state));
    match shortcut_chip(state, Action::TogglePanels) {
        Some(chip) => footer.child(panels_hint(chip)),
        None => footer,
    }
}

fn footer_text(content: String) -> El {
    text(content).font(type_::SECONDARY).color(colors().dim)
}

fn photo_counts(state: &State) -> El {
    let counts = format!(
        "{} photos · {} tagged · {} selected",
        grouped_thousands(state.image_count()),
        grouped_thousands(state.tagged_count()),
        grouped_thousands(state.selected_indices().len())
    );
    text(counts).font(type_::MONO).color(colors().dim)
}

fn panels_hint(chip: El) -> El {
    row()
        .gap(space::S)
        .center_y()
        .child(chip)
        .child(footer_text("Panels".into()))
}
