mod fields;

use photorig_ingest::CardFileCount;
use rune::{El, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::glyphs;
use super::marks::grouped_thousands;
use super::problem::problem_line;
use crate::ingest::{AvailableCard, CardOrigin, IngestOptions, IngestState};
use crate::state::{ProblemSource, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;
use crate::view_text::byte_size_text;

pub(crate) use fields::ingest_fields;

const MOST_FOLDERS_NAMED: usize = 8;

pub(super) fn ingest_dialog(state: &State) -> El {
    let (width, _) = size::DIALOG;
    col()
        .key("ingest-sheet")
        .w(width)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row())
        .child(overlay_scrolled(card_list(&state.ingest)))
        .child(add_folder_row())
        .child(el().w_full().h(size::HAIRLINE).fill(colors().line))
        .child(ingest_fields(state))
        .child(start_row(state))
}

fn title_row() -> El {
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close ingest")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("close-ingest");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(text("Ingest").font(type_::TITLE).color(colors().text))
        .child(spacer())
        .child(close)
}

fn card_list(ingest: &IngestState) -> El {
    let cards = ingest.available.all();
    let list = col()
        .key("card-list")
        .w_full()
        .max_h(size::CARD_LIST_MAX_HEIGHT)
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if cards.is_empty() {
        let none = text("No cards").font(type_::BODY).color(colors().dim);
        return list.center().child(none);
    }
    list.children(
        cards
            .iter()
            .enumerate()
            .map(|(position, card)| card_entry(ingest, position, card)),
    )
}

fn card_entry(ingest: &IngestState, position: usize, known: &AvailableCard) -> El {
    col()
        .key(format!("card-entry{position}"))
        .w_full()
        .child(card_row(ingest, position, known))
        .children(left_on_card_line(position, known))
}

fn left_on_card_line(position: usize, known: &AvailableCard) -> Option<El> {
    let left = known.left_on_card.as_ref().filter(|left| left.count > 0)?;
    Some(
        text(left_on_card_text(left.count))
            .key(format!("left-on-card{position}"))
            .font(type_::SECONDARY)
            .color(colors().dim)
            .w_full()
            .min_w(0.0)
            .pl(size::CARD_NOTE_INDENT)
            .pb(space::S)
            .truncate()
            .help(folder_list_text(&left.folders)),
    )
}

fn left_on_card_text(count: u32) -> String {
    match count {
        1 => "1 photo or video in another folder stays on the card".to_owned(),
        _ => format!(
            "{} photos or videos in other folders stay on the card",
            grouped_thousands(count as usize)
        ),
    }
}

fn folder_list_text(folders: &[String]) -> String {
    let listed: Vec<&str> = folders
        .iter()
        .take(MOST_FOLDERS_NAMED)
        .map(|folder| match folder.as_str() {
            "" => "top level",
            name => name,
        })
        .collect();
    let named = listed.join(", ");
    match folders.len() - listed.len() {
        0 => named,
        more => format!("{named} and {} more", grouped_thousands(more)),
    }
}

fn card_row(ingest: &IngestState, position: usize, known: &AvailableCard) -> El {
    let id = known.card.id();
    let is_copying = ingest.is_copying(id);
    let is_watched = ingest.watched_folder(id).is_some();
    let checkbox = Checkbox::new(known.checked && !is_copying && !is_watched)
        .label(known.card.label().to_owned())
        .hide_label()
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.ingest.available.toggle(id);
        })
        .build(kit())
        .pr(size::CHECKBOX_TRAILING_GAP)
        .key(format!("card-check{position}"));
    let amount = match (is_watched, is_copying) {
        (true, _) => Some(status_text("watching")),
        (false, true) => Some(status_text("copying")),
        (false, false) => card_amount(&ingest.options, position, known),
    };
    row()
        .key(format!("card{position}"))
        .w_full()
        .h(size::CARD_ROW)
        .gap(space::L)
        .center_y()
        .child(checkbox)
        .child(
            text(known.card.label().to_owned())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(
            el().w(size::SETTINGS_LABEL).child(
                text(known.media.label())
                    .font(type_::SECONDARY)
                    .color(colors().muted),
            ),
        )
        .child(row().w(size::CARD_AMOUNT).justify_end().children(amount))
        .child(card_actions(ingest, position, known))
}

fn card_actions(ingest: &IngestState, position: usize, known: &AvailableCard) -> El {
    let id = known.card.id();
    let is_copying = ingest.is_copying(id);
    let is_watched = ingest.watched_folder(id).is_some();
    let watch = (known.origin == CardOrigin::AddedFolder)
        .then(|| watch_checkbox(position, known, is_watched, is_copying));
    let button = match known.origin {
        CardOrigin::MountedVolume => Some(eject_button(ingest, position, known)),
        CardOrigin::AddedFolder => (!is_copying).then(|| remove_button(position, known)),
    };
    let button_slot = el()
        .w(size::ICON + space::M)
        .h(size::CARD_CANCEL)
        .center()
        .children(button);
    row()
        .w(size::CARD_ACTIONS)
        .gap(space::M)
        .center_y()
        .justify_end()
        .children(watch)
        .child(button_slot)
}

fn watch_checkbox(
    position: usize,
    known: &AvailableCard,
    is_watched: bool,
    is_copying: bool,
) -> El {
    let id = known.card.id();
    Checkbox::new(is_watched || known.watch)
        .label("Watch".to_owned())
        .disabled(is_copying)
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_watch(id);
        })
        .build(kit())
        .key(format!("watch{position}"))
}

fn card_amount(options: &IngestOptions, position: usize, known: &AvailableCard) -> Option<El> {
    let filters = options.ingest_filters();
    match known.selection(&filters) {
        Some(selection) => Some(files_and_size(
            &format!("card{position}"),
            file_count_text(selection.count),
            selection.bytes,
        )),
        // Ratings are read photo by photo, so the wait shows.
        None => filters.rated_only.then(|| status_text("reading")),
    }
}

fn status_text(status: &'static str) -> El {
    text(status).font(type_::MONO).color(colors().dim)
}

fn eject_button(ingest: &IngestState, position: usize, known: &AvailableCard) -> El {
    let id = known.card.id();
    IconButton::new(&glyphs::EJECT)
        .variant(IconButtonVariant::Ghost)
        .label("Eject card")
        .disabled(!ingest.can_eject_card(id))
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.eject_card_in_background(id);
        })
        .build(kit())
        .key(format!("eject-card{position}"))
}

fn remove_button(position: usize, known: &AvailableCard) -> El {
    let id = known.card.id();
    IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Remove folder")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_card_folder(id);
        })
        .build(kit())
        .key(format!("remove-card{position}"))
}

fn files_and_size(key: &str, files: String, bytes: u64) -> El {
    let part = |content: String, ink| text(content).font(type_::MONO).color(ink);
    row()
        .gap(space::XL)
        .center_y()
        .child(part(files, colors().dim).key(format!("{key}-files")))
        .child(part(byte_size_text(bytes), colors().text).key(format!("{key}-size")))
}

fn file_count_text(count: CardFileCount) -> String {
    match count.kept == count.total {
        true => files_text(count.total),
        false => format!(
            "{} of {}",
            grouped_thousands(count.kept as usize),
            grouped_thousands(count.total as usize)
        ),
    }
}

fn files_text(count: u32) -> String {
    match count {
        1 => "1 file".to_owned(),
        _ => format!("{} files", grouped_thousands(count as usize)),
    }
}

fn add_folder_row() -> El {
    let add = Button::new("Add folder…")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_card_folder(transaction);
        })
        .build(kit())
        .key("add-card-folder");
    let refresh = IconButton::new(&icons::REFRESH)
        .variant(IconButtonVariant::Ghost)
        .label("Refresh cards")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.refresh_cards();
        })
        .build(kit())
        .key("refresh-cards");
    row().w_full().child(add).child(spacer()).child(refresh)
}

fn start_row(state: &State) -> El {
    let ingest = &state.ingest;
    let active_template = state.metadata_tools.active_template_file.as_deref();
    let code_files = &state.settings.code_replacement_files;
    let problem = ingest
        .sheet_problem(active_template, code_files)
        .map(|problem| {
            let summary = text(problem.summary.clone())
                .font(type_::SECONDARY)
                .color(colors().text);
            problem_line(summary, &problem, ProblemSource::IngestSheet).key("ingest-problem")
        });
    let start = Button::new("Ingest")
        .variant(ButtonVariant::Contrast)
        .disabled(!ingest.can_start(active_template, code_files))
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_ingest(transaction);
        })
        .build(kit())
        .key("start-ingest");
    let total = ingest
        .amount_to_copy()
        .map(|amount| files_and_size("total", files_text(amount.files), amount.bytes));
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .children(problem)
        .child(spacer())
        .children(total)
        .child(start)
}
