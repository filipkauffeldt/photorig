use cull_core::Action;
use rune::{El, Icon, Tx, col, el, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::marks::grouped_thousands;
use super::{cards, uploads_list};
use crate::folder_identity::same_folder;
use crate::settings::PanelEdge;
use crate::state::{FolderRow, Overlay, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::upload::{queued_upload_count, sending_fraction};

pub(super) fn sidebar(state: &State) -> El {
    col()
        .key("sidebar")
        .w(state.panel_length(PanelEdge::Sidebar))
        .h_full()
        .px(space::L)
        .pt(space::S)
        .pb(space::XS)
        .gap(space::XXS)
        .child(
            row()
                .w_full()
                .h(size::HEADER - space::XL)
                .center_y()
                .child(spacer())
                .child(sidebar_toggle()),
        )
        .children(navigation(state))
        .children(cards::card_section(state, section_title("Cards", None)))
        .children(folder_section(state))
        .children(camera_section(state))
        .child(spacer())
        .child(settings_row(state))
}

pub(super) fn sidebar_toggle() -> El {
    IconButton::new(&icons::SIDEBAR)
        .variant(IconButtonVariant::Ghost)
        .label("Left sidebar")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleLeftSidebar, transaction);
        })
        .build(kit())
        .key("toggle-sidebar")
}

fn navigation(state: &State) -> [El; 3] {
    let ingest = action_row(
        "nav-ingest",
        &icons::DOWNLOAD,
        "Ingest",
        None,
        Action::Ingest,
    );
    let search = action_row(
        "nav-search",
        &icons::MAGNIFYING_GLASS,
        "Search",
        None,
        Action::Search,
    );
    [
        highlighted(ingest, state.overlay == Overlay::Ingest),
        highlighted(search, state.search.open),
        uploads_row(state),
    ]
}

fn uploads_row(state: &State) -> El {
    let trailing = row()
        .gap(space::S)
        .center_y()
        .children(queued_upload_count(state).map(photo_count))
        .child(send_button());
    let uploads = navigation_row(&icons::ARROW_UP, "Uploads", Some(trailing))
        .key("nav-uploads")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_uploads_panel();
        });
    let entry = col()
        .w_full()
        .gap(space::XXS)
        .child(highlighted(uploads, state.uploads_panel_open));
    let entry = match sending_fraction(state) {
        Some(fraction) => entry.child(
            row()
                .w_full()
                .px(space::L)
                .child(cards::progress_line(fraction)),
        ),
        None => entry,
    };
    entry.children(uploads_list::uploads_list(state))
}

fn send_button() -> El {
    Button::new("Send")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::UploadToDefaultDestination, transaction);
        })
        .build(kit())
        .key("uploads-send")
}

fn action_row(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    trailing: Option<El>,
    action: Action,
) -> El {
    navigation_row(glyph, label, trailing).key(key).on_press_tx(
        move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(action, transaction);
        },
    )
}

fn settings_row(state: &State) -> El {
    let settings = action_row(
        "nav-settings",
        &icons::SETTINGS_GEAR,
        "Settings",
        None,
        Action::OpenSettings,
    );
    highlighted(settings, state.overlay == Overlay::Settings)
}

fn folder_section(state: &State) -> Vec<El> {
    let open_button = IconButton::new(&icons::PLUS_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Open folder")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .build(kit())
        .key("open-folder");
    let sample_folder = state.shows_sample_content.then(|| {
        let current = navigation_row(
            &icons::FOLDER,
            &state.folder.name,
            Some(photo_count(state.photo_count())),
        );
        highlighted(current, true)
    });
    let recent = (state.recent_folders.iter())
        .enumerate()
        .map(|(position, folder)| recent_folder_row(state, position, folder));
    std::iter::once(section_title("Folders", Some(open_button)))
        .chain(sample_folder)
        .chain(recent)
        .collect()
}

fn recent_folder_row(state: &State, position: usize, folder: &FolderRow) -> El {
    let is_current =
        (state.folder.path.as_deref()).is_some_and(|open| same_folder(open, &folder.path));
    let count = match is_current {
        true => state.photo_count(),
        false => folder.photo_count,
    };
    let trailing = count_and_close_button(position, folder, count, is_current);
    let open_path = folder.path.clone();
    let middle_path = folder.path.clone();
    let entry = navigation_row(&icons::FOLDER, &folder.name, Some(trailing))
        .key(format!("folder{position}"))
        .hover_group()
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_folder(&open_path, transaction);
        })
        .on_middle_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_folder(&middle_path, transaction);
        })
        .on_secondary_press(move |state: &mut State, press, transaction: &mut Tx| {
            transaction.instant();
            state.open_folder_menu(position, press);
        });
    highlighted(entry, is_current)
}

fn count_and_close_button(
    position: usize,
    folder: &FolderRow,
    count: usize,
    always_shown: bool,
) -> El {
    let path = folder.path.clone();
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close folder")
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_folder(&path, transaction);
        })
        .build(kit())
        .key(format!("close-folder{position}"));
    let close = match always_shown {
        true => close,
        false => close.group_opacity(0.0, 1.0),
    };
    row()
        .gap(space::S)
        .center_y()
        .child(photo_count(count))
        .child(
            el().w(size::FOLDER_CLOSE)
                .h(size::FOLDER_CLOSE)
                .center()
                .child(close),
        )
}

fn camera_section(state: &State) -> Vec<El> {
    let cameras = &state.counts.by_camera;
    if cameras.is_empty() {
        return Vec::new();
    }
    let rows = cameras
        .iter()
        .enumerate()
        .map(|(position, (model, &count))| {
            let chosen = state.filter.camera.as_deref() == Some(model.as_str());
            let camera = model.clone();
            let entry = navigation_row(&icons::PHOTO, model, Some(photo_count(count)))
                .key(format!("camera{position}"))
                .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.filter.toggle_camera(&camera);
                    state.refresh_order(transaction);
                });
            highlighted(entry, chosen)
        });
    std::iter::once(section_title("Cameras", None))
        .chain(rows)
        .collect()
}

fn highlighted(entry: El, is_highlighted: bool) -> El {
    match is_highlighted {
        true => entry.fill(colors().raised),
        false => entry,
    }
}

pub(super) fn navigation_row(glyph: &'static Icon, label: &str, trailing: Option<El>) -> El {
    row()
        .w_full()
        .h(size::NAV_ROW)
        .pl(space::L)
        .pr(space::L)
        .gap(space::L)
        .radius(size::NAV_RADIUS)
        .center_y()
        .child(icon(glyph, size::ICON).color(colors().muted))
        .child(
            text(label.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().muted),
        )
        .children(trailing)
        .role("button")
        .hover_fill(colors().raised)
        .hit()
}

fn photo_count(count: usize) -> El {
    text(grouped_thousands(count))
        .font(type_::MONO)
        .color(colors().dim)
}

fn section_title(title: &'static str, trailing: Option<El>) -> El {
    row()
        .w_full()
        .px(space::L)
        .pt(space::XL)
        .pb(space::XS)
        .center_y()
        .child(text(title).font(type_::SECONDARY).color(colors().dim))
        .child(spacer())
        .children(trailing)
}
