use photorig_core::Action;
use rune::{El, Tx, el, icon, row, spacer, text};
use rune_kit::{ControlSize, Slider};

use super::batch_jobs::batch_progress_slot;
use super::files_not_shown::footer_notice;
use super::glyphs;
use super::greyed_out_without_photos;
use super::mark_filters::divider;
use super::marks::grouped_thousands;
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
        .gap(space::L)
        .center_y()
        .children(keymap_error.map(|error| error.color(colors().text)))
        .child(photo_counts(
            &state.photos,
            &state.browsing,
            state.folder.members.len(),
        ))
        .children(footer_notice(&state.folder.files_not_shown))
        .child(spacer())
        .children(batch_progress_slot(&state.batch_jobs))
        .child(greyed_out_without_photos(
            auto_advance_toggle(general.auto_advance),
            &state.photos,
        ))
        .child(greyed_out_without_photos(
            view_control(
                &state.browsing,
                state.browsing.grid().thumbnails_per_row(),
                state
                    .photos
                    .shows_only_a_preview_of(state.browsing.cursor()),
            ),
            &state.photos,
        ))
}

fn footer_text(content: String) -> El {
    text(content).font(type_::SECONDARY).color(colors().dim)
}

fn auto_advance_toggle(auto_advance: bool) -> El {
    let button = el()
        .key("auto-advance")
        .size(size::DOT_BUTTON, size::DOT_BUTTON)
        .radius(size::CHIP_RADIUS)
        .center()
        .role("switch")
        .checked(auto_advance)
        .label("Auto-advance")
        .help("Auto-advance")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleAutoAdvance, transaction);
        });
    let glyph = icon(&glyphs::AUTO_ADVANCE, size::ICON);
    match auto_advance {
        true => button
            .fill(colors().line_strong)
            .child(glyph.color(colors().text)),
        false => button
            .hover_fill(colors().raised)
            .child(glyph.color(colors().dim)),
    }
}

fn view_control(
    browsing: &Browsing,
    thumbnails_per_row: ThumbnailsPerRow,
    shows_only_a_preview: bool,
) -> El {
    let control = match browsing.view_mode() {
        ViewMode::Grid => Some(thumbnail_size_slider(thumbnails_per_row)),
        _ => zoom_level(browsing.zoomed_level(), shows_only_a_preview),
    };
    row()
        .key("view-control")
        .w(size::VIEW_CONTROL)
        .h(size::ICON)
        .center_y()
        .children(control.map(|control| {
            row()
                .w_full()
                .center_y()
                .child(divider())
                .child(spacer())
                .child(control)
        }))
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
    let end = |glyph| icon(glyph, size::SLIDER_ICON).color(colors().line_dim);
    row()
        .gap(space::S)
        .center_y()
        .child(end(&glyphs::SMALL_THUMBNAILS))
        .child(slider)
        .child(end(&glyphs::LARGE_THUMBNAILS))
}

fn zoom_level(zoomed_level: Option<f32>, shows_only_a_preview: bool) -> Option<El> {
    let level = zoomed_level?;
    let percent = format!("{:.0} %", level * 100.0);
    let label = match shows_only_a_preview {
        true => format!("Preview {percent}"),
        false => percent,
    };
    let shown = text(label).font(type_::SECONDARY).color(colors().dim);
    Some(
        row()
            .key("zoom-level")
            .w(size::ZOOM_LEVEL)
            .justify_end()
            .child(shown),
    )
}

fn photo_counts(photos: &Photos, browsing: &Browsing, folder_count: usize) -> El {
    let counts = photos.counts();
    let photos_shown = shown_of_total(browsing.order().grid().len(), photos.photo_count());
    let several_folders = (folder_count >= 2).then(|| Count::of(folder_count, "folders"));
    let tagged = (counts.tagged > 0).then(|| Count::of(counts.tagged, "tagged"));
    let selected_count = browsing.selection().len();
    let selected = (selected_count >= 2).then(|| Count::of(selected_count, "selected"));
    let photos_shown = Count {
        number: photos_shown,
        unit: format!("{}s", counts.noun()),
    };
    let in_words = [Some(&photos_shown)]
        .into_iter()
        .chain([&several_folders, &tagged, &selected].map(Option::as_ref))
        .flatten()
        .map(|count| format!("{} {}", count.number, count.unit))
        .collect::<Vec<_>>()
        .join(", ");
    row()
        .key("counts")
        .gap(space::L)
        .center_y()
        .label(in_words)
        .child(photos_shown.in_words())
        .children(several_folders.map(Count::in_words))
        .children(tagged.map(Count::beside_a_flag))
        .children(selected.map(|selected| {
            row()
                .gap(space::L)
                .center_y()
                .child(divider())
                .child(selected.in_words())
        }))
}

struct Count {
    number: String,
    unit: String,
}

impl Count {
    fn of(number: usize, unit: &str) -> Self {
        Self {
            number: grouped_thousands(number),
            unit: unit.to_owned(),
        }
    }

    fn in_words(self) -> El {
        row()
            .gap(space::XS)
            .center_y()
            .child(footer_number(self.number))
            .child(footer_text(self.unit))
    }

    fn beside_a_flag(self) -> El {
        row()
            .key("tagged-count")
            .gap(space::S)
            .center_y()
            .child(icon(&glyphs::TAGGED_FLAG, size::FLAG).color(colors().dim))
            .child(footer_number(self.number))
            .help("Tagged")
    }
}

fn shown_of_total(shown: usize, total: usize) -> String {
    match shown == total {
        true => grouped_thousands(total),
        false => format!(
            "{} of {}",
            grouped_thousands(shown),
            grouped_thousands(total)
        ),
    }
}

fn footer_number(number: String) -> El {
    text(number).font(type_::SECONDARY).color(colors().muted)
}
