use cull_core::Action;
use rune::{El, Tx, el, icon, row, spacer, text};
use rune_kit::{ControlSize, Slider};
use rune_theme_opencode::icons;

use super::greyed_out_without_photos;
use super::marks::{grouped_thousands, tag_square};
use crate::settings::ThumbnailsPerRow;
use crate::state::{State, ViewMode};
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn sheet_footer(state: &State) -> El {
    let keymap_error =
        (!state.keymap_problems.is_empty()).then(|| footer_text("Keymap error".into()));
    row()
        .key("footer")
        .w_full()
        .h(size::FOOTER)
        .px(size::SHEET_PAD)
        .gap(space::XL)
        .center_y()
        .child(folder_glyph())
        .child(
            footer_text(state.folder.display_path.clone())
                .shrink()
                .truncate(),
        )
        .children(keymap_error.map(|error| error.color(colors().text)))
        .child(spacer())
        .child(photo_counts(state))
        .children(
            [auto_advance_toggle(state), view_control(state)]
                .map(|control| greyed_out_without_photos(control, state)),
        )
}

fn folder_glyph() -> El {
    icon(&icons::FOLDER, size::ICON)
        .key("footer-folder")
        .color(colors().dim)
}

fn footer_text(content: String) -> El {
    text(content).font(type_::SECONDARY).color(colors().dim)
}

fn auto_advance_toggle(state: &State) -> El {
    let on = state.settings.general.auto_advance;
    row()
        .key("auto-advance")
        .gap(space::S)
        .center_y()
        .child(tag_square(on))
        .child(footer_text("Auto-advance".into()))
        .role("switch")
        .label("Auto-advance")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleAutoAdvance, transaction);
        })
}

fn view_control(state: &State) -> El {
    let slider = (state.view_mode == ViewMode::Grid).then(|| thumbnail_size_slider(state));
    row()
        .key("view-control")
        .w(size::SLIDER)
        .h(size::ICON)
        .center_y()
        .justify_end()
        .children(slider)
        .children(zoom_level(state))
}

fn thumbnail_size_slider(state: &State) -> El {
    let fraction = state.settings.general.thumbnails_per_row.size_fraction();
    let slider = Slider::new("thumbnail-size", fraction)
        .range(0.0..=1.0)
        .width(size::SLIDER)
        .control_size(ControlSize::Mini)
        .label("Thumbnail size")
        .hide_label()
        .on_change_tx(|state: &mut State, fraction, _, transaction: &mut Tx| {
            transaction.instant();
            let per_row = ThumbnailsPerRow::from_size_fraction(fraction);
            state.resize_thumbnails(per_row, None, transaction);
        })
        .build(kit());
    el().child(slider)
}

fn zoom_level(state: &State) -> Option<El> {
    let level = state.zoomed_level()?;
    let percent = format!("{:.0} %", level * 100.0);
    let shown = text(percent).font(type_::MONO).color(colors().dim);
    Some(row().key("zoom-level").w_full().justify_end().child(shown))
}

fn photo_counts(state: &State) -> El {
    let total = state.photo_count();
    let shown = state.order.grid().len();
    let photos = match shown == total {
        true => grouped_thousands(total),
        false => format!(
            "{} / {}",
            grouped_thousands(shown),
            grouped_thousands(total)
        ),
    };
    let counts = format!(
        "{photos} photos · {} tagged · {} selected",
        grouped_thousands(state.counts.tagged),
        grouped_thousands(state.selection.len())
    );
    text(counts)
        .key("counts")
        .font(type_::MONO)
        .color(colors().dim)
}
