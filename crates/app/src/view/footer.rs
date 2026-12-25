use photorig_core::Action;
use rune::{El, Tx, el, row, spacer, text};
use rune_kit::{ControlSize, Slider};

use super::batch_jobs::batch_progress_slot;
use super::files_not_shown::footer_notice;
use super::greyed_out_without_photos;
use super::marks::{grouped_thousands, switch_square};
use crate::state::{Browsing, Photos, State, ViewMode};
use crate::theme::{colors, kit, size, space, type_};
use crate::thumbnails_per_row::ThumbnailsPerRow;

pub(super) fn sheet_footer(state: &State) -> El {
    let keymap_error =
        (!state.notices.keymap_problems().is_empty()).then(|| footer_text("Keymap error".into()));
    let general = &state.settings.general;
    row()
        .key("footer")
        .w_full()
        .h(size::FOOTER)
        .px(size::SHEET_PAD)
        .gap(space::XL)
        .center_y()
        .children(keymap_error.map(|error| error.color(colors().text)))
        .children(batch_progress_slot(&state.batch_jobs))
        .child(spacer())
        .child(photo_counts(
            &state.photos,
            &state.browsing,
            state.folder.members.len(),
        ))
        .children(footer_notice(&state.folder.files_not_shown))
        .children(
            [
                auto_advance_toggle(general.auto_advance),
                view_control(
                    &state.browsing,
                    state.browsing.grid().thumbnails_per_row(),
                    state
                        .photos
                        .shows_only_a_preview_of(state.browsing.cursor()),
                ),
            ]
            .map(|control| greyed_out_without_photos(control, &state.photos)),
        )
}

fn footer_text(content: String) -> El {
    text(content).font(type_::SECONDARY).color(colors().dim)
}

fn auto_advance_toggle(auto_advance: bool) -> El {
    row()
        .key("auto-advance")
        .gap(space::S)
        .center_y()
        .child(switch_square(auto_advance))
        .child(footer_text("Auto-advance".into()))
        .role("switch")
        .label("Auto-advance")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleAutoAdvance, transaction);
        })
}

fn view_control(
    browsing: &Browsing,
    thumbnails_per_row: ThumbnailsPerRow,
    shows_only_a_preview: bool,
) -> El {
    let slider =
        (browsing.view_mode() == ViewMode::Grid).then(|| thumbnail_size_slider(thumbnails_per_row));
    row()
        .key("view-control")
        .w(size::SLIDER)
        .h(size::ICON)
        .center_y()
        .justify_end()
        .children(slider)
        .children(zoom_level(browsing.zoomed_level(), shows_only_a_preview))
}

fn thumbnail_size_slider(thumbnails_per_row: ThumbnailsPerRow) -> El {
    let fraction = thumbnails_per_row.size_fraction();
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

fn zoom_level(zoomed_level: Option<f32>, shows_only_a_preview: bool) -> Option<El> {
    let level = zoomed_level?;
    let percent = format!("{:.0} %", level * 100.0);
    let label = match shows_only_a_preview {
        true => format!("Preview {percent}"),
        false => percent,
    };
    let shown = text(label).font(type_::MONO).color(colors().dim);
    Some(row().key("zoom-level").w_full().justify_end().child(shown))
}

fn photo_counts(photos: &Photos, browsing: &Browsing, folder_count: usize) -> El {
    let total = photos.photo_count();
    let shown = browsing.order().grid().len();
    let photos_text = match shown == total {
        true => grouped_thousands(total),
        false => format!(
            "{} / {}",
            grouped_thousands(shown),
            grouped_thousands(total)
        ),
    };
    let folders = match folder_count {
        several @ 2.. => format!(" · {} folders", grouped_thousands(several)),
        _ => String::new(),
    };
    let counts = format!(
        "{photos_text} {}s{folders} · {} tagged · {} selected",
        photos.counts().noun(),
        grouped_thousands(photos.counts().tagged),
        grouped_thousands(browsing.selection().len())
    );
    text(counts)
        .key("counts")
        .font(type_::MONO)
        .color(colors().dim)
}
