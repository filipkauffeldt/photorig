use photorig_core::{Action, ColorLabel, Rating};
use rune::{El, Tx, el, row, text};
use rune_kit::{Menu, MenuItem, Placement};

use crate::settings::SortOrder;
use crate::state::{AutoAdvance, EditorStep, FolderMenuTarget, Mark, State};
use crate::theme::{colors, kit, size, space, type_};

const SORTS_BY_PHOTO_DATA: usize = 2;

pub(super) fn photo_menu_layer(state: &State) -> Vec<El> {
    let Some((x, y)) = state.menus.photo_menu() else {
        return Vec::new();
    };
    let mut layer = Vec::new();
    let trigger = Menu::new("photo-menu")
        .label("Photo")
        .min_width(230.0)
        .at(x, y)
        .open(true)
        .modal_secondary_repost(true)
        .on_close_tx(|state: &mut State, _: &mut Tx| state.menus.close_photo_menu())
        .item(tag_item(state))
        .item(rating_item(state))
        .item(label_item(state))
        .separator_keyed("menu-marks-sep")
        .item(action_item(
            "menu-copy-metadata",
            "Copy metadata",
            Action::CopyMetadataDefault,
        ))
        .item(
            MenuItem::new("Paste metadata")
                .key("menu-paste-metadata")
                .disabled(state.metadata_tools.copied_metadata().is_none())
                .on_select_tx(run_action(Action::PasteMetadata)),
        )
        .item(action_item(
            "menu-same-as-previous",
            "Same as previous",
            Action::PastePreviousMetadata,
        ))
        .item(action_item(
            "menu-apply-template",
            apply_template_label(state),
            Action::ApplyTemplate,
        ))
        .separator_keyed("menu-metadata-sep")
        .item(action_item(
            "menu-rotate-left",
            "Rotate left",
            Action::RotateLeft,
        ))
        .item(action_item(
            "menu-rotate-right",
            "Rotate right",
            Action::RotateRight,
        ))
        .separator_keyed("menu-rotate-sep")
        .item(action_item(
            "menu-open-in-editor",
            "Open in editor",
            Action::OpenInEditor,
        ))
        .item(command_item(
            "menu-open-default",
            "Open with default app",
            |state, transaction| {
                state.open_selection_with_default_app(transaction);
            },
        ))
        .item(action_item(
            "menu-reveal",
            "Reveal in file manager",
            Action::RevealSelection,
        ))
        .item(command_item(
            "menu-copy-path",
            "Copy path",
            |state, transaction| {
                state.copy_selected_paths(transaction);
            },
        ))
        .separator_keyed("menu-open-sep")
        .item(action_item(
            "menu-rename",
            "Rename…",
            Action::RenameSelection,
        ))
        .item(action_item(
            "menu-copy-to",
            "Copy to folder…",
            Action::CopySelectionToFolder,
        ))
        .item(action_item(
            "menu-move-to",
            "Move to folder…",
            Action::MoveSelectionToFolder,
        ))
        .item(action_item(
            "menu-delete",
            "Delete…",
            Action::DeleteSelection,
        ))
        .separator_keyed("menu-files-sep")
        .item(action_item(
            "menu-send",
            "Send",
            Action::UploadToDefaultDestination,
        ))
        .item(action_item(
            "menu-upload",
            "Upload…",
            Action::OpenUploadDialog,
        ))
        .item(action_item(
            "menu-export",
            "Export…",
            Action::ExportSelection,
        ))
        .item(action_item(
            "menu-shift-time",
            "Shift capture time…",
            Action::ShiftCaptureTime,
        ))
        .build(kit(), &mut layer);
    layer.push(trigger);
    layer
}

pub(super) fn folder_menu_layer(state: &State) -> Vec<El> {
    let Some(menu) = state.menus.folder_menu() else {
        return Vec::new();
    };
    let mut layer = Vec::new();
    let folder_menu = match menu.target {
        FolderMenuTarget::All => all_folders_menu(menu.point),
        FolderMenuTarget::Row(_) => one_folder_menu(state, menu.point),
    };
    let trigger = folder_menu.build(kit(), &mut layer);
    layer.push(trigger);
    layer
}

fn all_folders_menu(point: (f32, f32)) -> Menu {
    open_folder_menu_at("All", point).item(folder_item(
        "folder-menu-close-all",
        "Close all…",
        |state, transaction| {
            transaction.instant();
            state.ask_to_close_all();
        },
    ))
}

fn open_folder_menu_at(label: &'static str, point: (f32, f32)) -> Menu {
    Menu::new("folder-menu")
        .label(label)
        .min_width(190.0)
        .at(point.0, point.1)
        .open(true)
        .modal_secondary_repost(true)
        .on_close_tx(|state: &mut State, _: &mut Tx| state.menus.close_folder_menu())
}

fn one_folder_menu(state: &State, point: (f32, f32)) -> Menu {
    let folder_menu = open_folder_menu_at("Folder", point)
        .item(folder_item(
            "folder-menu-reveal",
            "Reveal",
            |state, transaction| {
                state.reveal_folder_menu_target(transaction);
            },
        ))
        .separator_keyed("folder-menu-sep")
        .item(folder_item(
            "folder-menu-remove",
            "Remove from list",
            |state, transaction| {
                transaction.instant();
                state.remove_folder_menu_target_from_list(transaction);
            },
        ));
    match state.folders_removed_with_the_subfolders_of_the_menu_target() {
        Some(removed) => folder_menu.item(remove_with_subfolders_item(removed)),
        None => folder_menu,
    }
}

fn remove_with_subfolders_item(removed: usize) -> MenuItem {
    folder_item(
        "folder-menu-remove-tree",
        "Remove with subfolders",
        |state, transaction| {
            transaction.instant();
            state.remove_folder_menu_target_with_subfolders(transaction);
        },
    )
    .shortcut(removed.to_string())
    .a11y_label(format!("Remove with subfolders, {removed} folders"))
}

fn folder_item(key: &'static str, label: &'static str, run: fn(&mut State, &mut Tx)) -> MenuItem {
    MenuItem::new(label).key(key).on_select_tx(run)
}

pub(super) fn sort_menu_layer(state: &State) -> Vec<El> {
    if !state.menus.sort_menu_is_open() {
        return Vec::new();
    }
    let mut layer = Vec::new();
    let mut menu = Menu::new("sort-menu")
        .label("Sort")
        .min_width(170.0)
        .placement(Placement::BottomEnd)
        .open(true)
        .modal_secondary_repost(true)
        .on_close_tx(|state: &mut State, _: &mut Tx| state.menus.close_sort_menu());
    for (position, sort) in SortOrder::ALL.into_iter().enumerate() {
        if position == SORTS_BY_PHOTO_DATA {
            menu = menu.separator_keyed("sort-menu-sep");
        }
        menu = menu.item(sort_item(state, sort));
    }
    menu.build(kit(), &mut layer);
    layer
}

fn sort_item(state: &State, sort: SortOrder) -> MenuItem {
    MenuItem::new(sort.name())
        .key(sort_item_key(sort))
        .checked(state.settings.general.sort == sort)
        .on_select_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_sort_menu();
            state.sort_by(sort, transaction);
        })
}

fn sort_item_key(sort: SortOrder) -> String {
    format!("sort-{}", sort.name().to_lowercase().replace(' ', "-"))
}

pub(super) fn template_menu_layer(state: &State) -> Vec<El> {
    let Some((x, y)) = state.metadata_tools.template_menu() else {
        return Vec::new();
    };
    let mut layer = Vec::new();
    let trigger = Menu::new("template-menu")
        .label("Template")
        .min_width(180.0)
        .at(x, y)
        .open(true)
        .modal_secondary_repost(true)
        .on_close_tx(|state: &mut State, _: &mut Tx| state.metadata_tools.close_template_menu())
        .item(
            MenuItem::new("Edit template")
                .key("template-menu-edit")
                .disabled(state.settings.metadata_template.is_none())
                .on_select_tx(|state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.metadata_tools.close_template_menu();
                    state.edit_active_template(transaction);
                }),
        )
        .item(
            MenuItem::new("New template")
                .key("template-menu-new")
                .on_select_tx(|state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.metadata_tools.close_template_menu();
                    state.edit_template(EditorStep::New, transaction);
                }),
        )
        .build(kit(), &mut layer);
    layer.push(trigger);
    layer
}

fn run_action(action: Action) -> impl Fn(&mut State, &mut Tx) {
    move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.menus.close_photo_menu();
        state.apply(action, transaction);
    }
}

fn apply_template_label(state: &State) -> &'static str {
    match state.settings.metadata_template {
        Some(_) => "Apply template",
        None => "Apply template…",
    }
}

fn action_item(key: &'static str, label: &'static str, action: Action) -> MenuItem {
    MenuItem::new(label)
        .key(key)
        .on_select_tx(run_action(action))
}

fn command_item(key: &'static str, label: &'static str, run: fn(&mut State, &mut Tx)) -> MenuItem {
    MenuItem::new(label)
        .key(key)
        .on_select_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            run(state, transaction);
        })
}

fn tag_item(state: &State) -> MenuItem {
    let all_tagged = state.browsing.action_targets().iter().all(|&index| {
        state
            .photos
            .record(index)
            .is_some_and(|record| record.tagged)
    });
    let label = match all_tagged {
        true => "Untag",
        false => "Tag",
    };
    MenuItem::new(label)
        .key("menu-tag")
        .checked(all_tagged)
        .on_select_tx(run_action(Action::ToggleTag))
}

fn rating_item(state: &State) -> MenuItem {
    MenuItem::new("Rating")
        .key("menu-rating")
        .lead(rating_swatches(state))
}

fn label_item(state: &State) -> MenuItem {
    MenuItem::new("Label")
        .key("menu-label")
        .lead(label_swatches(state))
}

fn rating_swatches(state: &State) -> El {
    let shared = shared_rating(state);
    row()
        .key("menu-rating-swatches")
        .gap(space::XS)
        .center_y()
        .children((0..=5u8).map(|rating| rating_swatch(shared, rating)))
}

fn rating_swatch(shared: Option<Rating>, rating: u8) -> El {
    let shown = match rating {
        0 => "×".to_owned(),
        other => other.to_string(),
    };
    let ink = match shared == Some(Rating(rating)) {
        true => colors().text,
        false => colors().muted,
    };
    el().key(format!("menu-rating-{rating}"))
        .size(size::MENU_SWATCH, size::MENU_SWATCH)
        .radius(size::MENU_SWATCH_RADIUS)
        .center()
        .hover_fill(colors().hover)
        .hit()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            state.mark(
                Mark::Rate(Rating(rating)),
                AutoAdvance::FollowsSetting,
                transaction,
            );
        })
        .child(text(shown).font(type_::MONO).color(ink))
}

fn label_swatches(state: &State) -> El {
    let shared = shared_label(state);
    let mut swatches: Vec<El> = [
        ColorLabel::Red,
        ColorLabel::Yellow,
        ColorLabel::Green,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ]
    .into_iter()
    .map(|label| label_swatch(shared, label))
    .collect();
    swatches.push(clear_label_swatch(shared));
    row()
        .key("menu-label-swatches")
        .gap(space::XS)
        .center_y()
        .children(swatches)
}

fn label_swatch(shared: Option<ColorLabel>, label: ColorLabel) -> El {
    let dot = el()
        .size(size::MENU_DOT, size::MENU_DOT)
        .radius(size::MENU_DOT / 2.0)
        .fill(crate::theme::label_color(label));
    let frame = el()
        .key(format!("menu-label-{label:?}"))
        .size(size::MENU_SWATCH, size::MENU_SWATCH)
        .radius(size::MENU_SWATCH_RADIUS)
        .center()
        .hover_fill(colors().hover)
        .hit()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            state.mark(
                Mark::ToggleLabel(label),
                AutoAdvance::FollowsSetting,
                transaction,
            );
        })
        .child(dot);
    match shared == Some(label) {
        true => frame.outline(size::OUTLINE, 1.0, colors().text),
        false => frame,
    }
}

fn clear_label_swatch(shared: Option<ColorLabel>) -> El {
    let ink = match shared {
        Some(_) => colors().muted,
        None => colors().text,
    };
    el().key("menu-label-clear")
        .size(size::MENU_SWATCH, size::MENU_SWATCH)
        .radius(size::MENU_SWATCH_RADIUS)
        .center()
        .hover_fill(colors().hover)
        .hit()
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            state.mark(Mark::ClearLabel, AutoAdvance::FollowsSetting, transaction);
        })
        .child(text("·").font(type_::MONO).color(ink))
}

fn shared_rating(state: &State) -> Option<Rating> {
    let targets = state.browsing.action_targets();
    let first = targets
        .first()
        .and_then(|&index| state.photos.record(index))?;
    let shared = targets.iter().all(|&index| {
        state
            .photos
            .record(index)
            .is_some_and(|record| record.rating == first.rating)
    });
    shared.then_some(first.rating)
}

fn shared_label(state: &State) -> Option<ColorLabel> {
    let targets = state.browsing.action_targets();
    let first = targets
        .first()
        .and_then(|&index| state.photos.record(index))?;
    let shared = targets.iter().all(|&index| {
        state
            .photos
            .record(index)
            .is_some_and(|record| record.label == first.label)
    });
    shared.then_some(first.label).flatten()
}
