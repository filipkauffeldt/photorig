use std::path::Path;

use photorig_core::{Action, ColorLabel, Rating};
use rune::{Color, El, Tx, el, row, text};
use rune_kit::{Menu, MenuItem, Placement};

use super::marks::{MOST_STARS, rejected_mark};
use crate::action_names::action_name;
use crate::settings::{Settings, SortOrder};
use crate::state::{
    AutoAdvance, Browsing, EditorStep, FolderList, FolderMenuTarget, Mark, Menus, MetadataTools,
    Photos, State, folders_removed_with_the_subfolders_of_the_menu_target,
};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::photo_name::{color_label_name, stars_in_words};

const SORTS_BY_PHOTO_DATA: usize = 2;

pub(super) fn photo_menu_layer(state: &State) -> Vec<El> {
    let Some((x, y)) = state.menus.photo_menu() else {
        return Vec::new();
    };
    let can_paste_metadata = state.metadata_tools.copied_metadata().is_some();
    let can_rotate =
        (state.browsing.action_targets().into_iter()).any(|index| !state.photos.is_video(index));
    let can_crop =
        (state.browsing.focused_index()).is_some_and(|index| !state.photos.is_video(index));
    let mut layer = Vec::new();
    let trigger = Menu::new("photo-menu")
        .label("Photo")
        .min_width(230.0)
        .at(x, y)
        .open(true)
        .modal_secondary_repost(true)
        .on_close_tx(|state: &mut State, _: &mut Tx| state.menus.close_photo_menu())
        .item(tag_item(&state.photos, &state.browsing))
        .item(rating_item(shared_rating(&state.photos, &state.browsing)))
        .item(label_item(shared_label(&state.photos, &state.browsing)))
        .separator_keyed("menu-marks-sep")
        .item(action_item(
            "menu-copy-metadata",
            "Copy metadata",
            Action::CopyMetadataDefault,
        ))
        .item(
            MenuItem::new("Paste metadata")
                .key("menu-paste-metadata")
                .disabled(!can_paste_metadata)
                .on_select_tx(run_action(Action::PasteMetadata)),
        )
        .item(action_item(
            "menu-same-as-previous",
            "Same as previous",
            Action::PastePreviousMetadata,
        ))
        .item(action_item(
            "menu-apply-template",
            apply_template_label(state.metadata_tools.active_template_file.as_deref()),
            Action::ApplyTemplate,
        ))
        .separator_keyed("menu-metadata-sep")
        .item(
            action_item("menu-rotate-left", "Rotate left", Action::RotateLeft)
                .disabled(!can_rotate),
        )
        .item(
            action_item("menu-rotate-right", "Rotate right", Action::RotateRight)
                .disabled(!can_rotate),
        )
        .item(action_item("menu-crop", "Crop", Action::Crop).disabled(!can_crop))
        .item(action_item("menu-copy-crop", "Copy crop", Action::CopyCrop).disabled(!can_crop))
        .item(
            command_item("menu-paste-crop", "Paste crop", |state, transaction| {
                // why: the menu is about the selected photos, also over the open crop tool.
                state.keep_open_crop();
                state.apply(Action::PasteCrop, transaction);
            })
            .disabled(!state.cropping.clipboard.holds_a_crop()),
        )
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

pub(super) fn folder_menu_layer(folder_list: &FolderList, menus: &Menus) -> Vec<El> {
    let Some(menu) = menus.folder_menu() else {
        return Vec::new();
    };
    let point = menu.point;
    let target = menu.target;
    let mut layer = Vec::new();
    let folder_menu = match target {
        FolderMenuTarget::All => all_folders_menu(point),
        FolderMenuTarget::Row(_) => one_folder_menu(
            point,
            folders_removed_with_the_subfolders_of_the_menu_target(target, folder_list),
        ),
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

fn one_folder_menu(point: (f32, f32), removed: Option<usize>) -> Menu {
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
    match removed {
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

pub(super) fn sort_menu_layer(settings: &Settings, menus: &Menus) -> Vec<El> {
    if !menus.sort_menu_is_open() {
        return Vec::new();
    }
    let current_sort = settings.general.sort;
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
        menu = menu.item(sort_item(current_sort == sort, sort));
    }
    menu = menu.separator_keyed("sort-menu-reverse-sep").item(
        MenuItem::new("Reverse order")
            .key("sort-reverse-order")
            .checked(settings.general.reverse_sort)
            .on_select_tx(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.menus.close_sort_menu();
                state.toggle_reverse_sort(transaction);
            }),
    );
    menu.build(kit(), &mut layer);
    layer
}

fn sort_item(checked: bool, sort: SortOrder) -> MenuItem {
    MenuItem::new(sort.name())
        .key(sort_item_key(sort))
        .checked(checked)
        .on_select_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_sort_menu();
            state.sort_by(sort, transaction);
        })
}

fn sort_item_key(sort: SortOrder) -> String {
    format!("sort-{}", sort.name().to_lowercase().replace(' ', "-"))
}

pub(super) fn template_menu_layer(metadata_tools: &MetadataTools) -> Vec<El> {
    let Some((x, y)) = metadata_tools.template_menu() else {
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
                .disabled(metadata_tools.active_template_file.is_none())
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

fn apply_template_label(template: Option<&Path>) -> &'static str {
    match template {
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

fn tag_item(photos: &Photos, browsing: &Browsing) -> MenuItem {
    let all_tagged = browsing
        .action_targets()
        .iter()
        .all(|&index| photos.record(index).is_some_and(|record| record.tagged));
    let label = match all_tagged {
        true => "Untag",
        false => "Tag",
    };
    MenuItem::new(label)
        .key("menu-tag")
        .checked(all_tagged)
        .on_select_tx(run_action(Action::ToggleTag))
}

fn rating_item(shared: Option<Rating>) -> MenuItem {
    MenuItem::new("Rating")
        .key("menu-rating")
        .lead(rating_swatches(shared))
}

fn label_item(shared: Option<ColorLabel>) -> MenuItem {
    MenuItem::new("Label")
        .key("menu-label")
        .lead(label_swatches(shared))
}

fn rating_swatches(shared: Option<Rating>) -> El {
    row()
        .key("menu-rating-swatches")
        .gap(space::XS)
        .center_y()
        .children(
            (0..=MOST_STARS)
                .filter_map(Rating::new)
                .map(|rating| rating_swatch(shared, rating)),
        )
        .child(reject_swatch(shared))
}

fn rating_swatch(shared: Option<Rating>, rating: Rating) -> El {
    let shown = match rating.stars() {
        0 => "×".to_owned(),
        stars => stars.to_string(),
    };
    let content = text(shown)
        .font(type_::MONO)
        .color(swatch_ink(shared, rating));
    let key = format!("menu-rating-{}", rating.stars());
    mark_swatch(key, Mark::Rate(rating), content).label(stars_in_words(rating.stars()))
}

fn reject_swatch(shared: Option<Rating>) -> El {
    let ink = swatch_ink(shared, Rating::REJECTED);
    let content = rejected_mark(size::REJECTED_MARK, ink);
    mark_swatch(
        "menu-rating-rejected".to_owned(),
        Mark::ToggleReject,
        content,
    )
    .label(action_name(Action::ToggleReject))
}

fn swatch_ink(shared: Option<Rating>, rating: Rating) -> Color {
    match shared == Some(rating) {
        true => colors().text,
        false => colors().muted,
    }
}

fn mark_swatch(key: String, mark: Mark, content: El) -> El {
    el().key(key)
        .size(size::MENU_SWATCH, size::MENU_SWATCH)
        .radius(size::MENU_SWATCH_RADIUS)
        .center()
        .hover_fill(colors().hover)
        .hit()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            state.mark(mark, AutoAdvance::FollowsSetting, transaction);
        })
        .child(content)
}

fn label_swatches(shared: Option<ColorLabel>) -> El {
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
        .label(color_label_name(label))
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
        .label("No label")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.menus.close_photo_menu();
            state.mark(Mark::ClearLabel, AutoAdvance::FollowsSetting, transaction);
        })
        .child(text("·").font(type_::MONO).color(ink))
}

fn shared_rating(photos: &Photos, browsing: &Browsing) -> Option<Rating> {
    let targets = browsing.action_targets();
    let first = targets.first().and_then(|&index| photos.record(index))?;
    let shared = targets.iter().all(|&index| {
        photos
            .record(index)
            .is_some_and(|record| record.rating == first.rating)
    });
    shared.then_some(first.rating)
}

fn shared_label(photos: &Photos, browsing: &Browsing) -> Option<ColorLabel> {
    let targets = browsing.action_targets();
    let first = targets.first().and_then(|&index| photos.record(index))?;
    let shared = targets.iter().all(|&index| {
        photos
            .record(index)
            .is_some_and(|record| record.label == first.label)
    });
    shared.then_some(first.label).flatten()
}
