use std::path::Path;

use photorig_core::{Action, ColorLabel, Rating};
use rune::{El, Icon, Tx, el, icon, row, spacer, text};
use rune_kit::glyphs as kit_glyphs;
use rune_kit::{Menu, MenuItem, Placement};

use super::glyphs as view_glyphs;
use super::mark_filters::{divider, option_mark};
use super::marks::{CROP, LABELS, MOST_STARS};
use crate::action_names::action_name;
use crate::saved_filters::label_name;
use crate::settings::{Settings, SortOrder};
use crate::state::{
    AutoAdvance, Browsing, EditorStep, FlagOption, FolderList, FolderMenuTarget, LabelOption, Mark,
    MarkOption, Menus, MetadataTools, Photos, Standing, State,
    folders_removed_with_the_subfolders_of_the_menu_target,
};
use crate::theme::{colors, kit, size, space};
use crate::view::photo_name::stars_in_words;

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
        .custom(flag_and_rating_row(
            all_targets_are_tagged(&state.photos, &state.browsing),
            shared_rating(&state.photos, &state.browsing),
        ))
        .custom(label_row(shared_label(&state.photos, &state.browsing)))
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
        .custom(rotate_row(can_rotate))
        .custom(crop_row(can_crop, state.cropping.clipboard.holds_a_crop()))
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

fn flag_and_rating_row(all_tagged: bool, shared: Option<Rating>) -> El {
    let stars = (1..=MOST_STARS)
        .filter_map(Rating::new)
        .map(|rating| star_cell(shared, rating));
    cell_row("menu-flags-and-rating")
        .child(tag_cell(all_tagged))
        .child(reject_cell(shared == Some(Rating::REJECTED)))
        .child(divider().mx(space::S))
        .children(stars)
}

fn tag_cell(all_tagged: bool) -> El {
    let name = match all_tagged {
        true => "Untag",
        false => "Tag",
    };
    let flag = option_mark(MarkOption::Flag(FlagOption::Tagged), Standing::Shown);
    toggle_cell("menu-tag", name, all_tagged, run_action(Action::ToggleTag)).child(flag)
}

fn reject_cell(rejected: bool) -> El {
    let flag = option_mark(MarkOption::Flag(FlagOption::Rejected), Standing::Shown);
    toggle_cell(
        "menu-rating-rejected",
        action_name(Action::ToggleReject),
        rejected,
        run_mark(Mark::ToggleReject),
    )
    .child(flag)
}

fn star_cell(shared: Option<Rating>, rating: Rating) -> El {
    let stars = rating.stars();
    let filled = shared.is_some_and(|shared| shared.stars() >= stars);
    let (glyph, ink) = match filled {
        true => (&view_glyphs::STAR_FILLED, colors().text),
        false => (&view_glyphs::STAR, colors().muted),
    };
    let current = shared == Some(rating);
    let (chosen, tooltip) = match current {
        true => (Rating::default(), "Clear rating".to_owned()),
        false => (rating, stars_in_words(stars)),
    };
    let cell = menu_cell(format!("menu-rating-{stars}"), "menuitemradio")
        .w(size::FILTER_STAR)
        .label(stars_in_words(stars))
        .help(tooltip)
        .checked(current);
    choosable(cell, run_mark(Mark::Rate(chosen))).child(icon(glyph, size::ICON).color(ink))
}

fn label_row(shared: Option<ColorLabel>) -> El {
    let dots = LABELS.into_iter().map(|label| {
        let option = LabelOption::Label(label);
        toggle_cell(
            format!("menu-label-{label:?}"),
            label_name(option),
            shared == Some(label),
            run_mark(Mark::ToggleLabel(label)),
        )
        .child(option_mark(MarkOption::Label(option), Standing::Shown))
    });
    let no_label = LabelOption::NoLabel;
    let clear = menu_cell("menu-label-clear", "menuitem")
        .label(label_name(no_label))
        .help(label_name(no_label));
    let ring = option_mark(MarkOption::Label(no_label), Standing::Shown);
    cell_row("menu-labels")
        .children(dots)
        .child(choosable(clear, run_mark(Mark::ClearLabel)).child(ring))
}

fn rotate_row(can_rotate: bool) -> El {
    let rotations = [
        action_cell(
            "menu-rotate-left",
            "Rotate left",
            &view_glyphs::ROTATE_LEFT,
            can_rotate,
            run_action(Action::RotateLeft),
        ),
        action_cell(
            "menu-rotate-right",
            "Rotate right",
            &view_glyphs::ROTATE_RIGHT,
            can_rotate,
            run_action(Action::RotateRight),
        ),
    ];
    named_cell_row("menu-rotate", "Rotate", can_rotate, rotations)
}

fn crop_row(can_crop: bool, holds_a_crop: bool) -> El {
    let crops = [
        action_cell(
            "menu-crop",
            "Crop",
            &CROP,
            can_crop,
            run_action(Action::Crop),
        ),
        action_cell(
            "menu-copy-crop",
            "Copy crop",
            &kit_glyphs::COPY,
            can_crop,
            run_action(Action::CopyCrop),
        ),
        action_cell(
            "menu-paste-crop",
            "Paste crop",
            &view_glyphs::PASTE,
            holds_a_crop,
            paste_crop,
        ),
    ];
    named_cell_row("menu-crop-row", "Crop", can_crop || holds_a_crop, crops)
}

fn paste_crop(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.menus.close_photo_menu();
    // why: the menu is about the selected photos, also over the open crop tool.
    state.keep_open_crop();
    state.apply(Action::PasteCrop, transaction);
}

fn cell_row(key: &'static str) -> El {
    row().key(key).h(size::MENU_ROW).px(space::S).center_y()
}

fn named_cell_row(
    key: &'static str,
    name: &'static str,
    any_enabled: bool,
    cells: impl IntoIterator<Item = El>,
) -> El {
    let title = text(name)
        .font(kit().ty.ui_compact)
        .color(kit().c.text_base)
        .opacity(enabled_opacity(any_enabled));
    row()
        .key(key)
        .h(size::MENU_ROW)
        .pl(space::MENU_TEXT)
        .pr(space::S)
        .gap(space::XS)
        .center_y()
        .child(title)
        .child(spacer())
        .children(cells)
}

fn menu_cell(key: impl Into<String>, role: &'static str) -> El {
    el().focus_ring(size::KEYS_RING, 0.0, colors().text)
        .key(key.into())
        .size(size::FILTER_CELL, size::FILTER_CELL)
        .radius(size::CHIP_RADIUS)
        .center()
        .role(role)
}

fn choosable(cell: El, choose: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    cell.focusable(true)
        .hover_fill(colors().hover)
        .hit()
        .on_press(choose)
}

fn toggle_cell(
    key: impl Into<String>,
    name: &str,
    on: bool,
    toggle: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let cell = menu_cell(key, "menuitemcheckbox")
        .label(name)
        .help(name)
        .checked(on);
    let cell = match on {
        true => cell.fill(colors().line_strong),
        false => cell,
    };
    choosable(cell, toggle)
}

fn action_cell(
    key: &'static str,
    name: &'static str,
    glyph: &'static Icon,
    enabled: bool,
    choose: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let cell = menu_cell(key, "menuitem")
        .label(name)
        .help(name)
        .child(icon(glyph, size::ICON).color(kit().c.text_base))
        .opacity(enabled_opacity(enabled));
    match enabled {
        true => choosable(cell, choose),
        false => cell.disabled(true),
    }
}

fn enabled_opacity(enabled: bool) -> f32 {
    match enabled {
        true => 1.0,
        false => size::DISABLED,
    }
}

fn run_mark(mark: Mark) -> impl Fn(&mut State, &mut Tx) {
    move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.menus.close_photo_menu();
        state.mark(mark, AutoAdvance::FollowsSetting, transaction);
    }
}

fn all_targets_are_tagged(photos: &Photos, browsing: &Browsing) -> bool {
    browsing
        .action_targets()
        .iter()
        .all(|&index| photos.record(index).is_some_and(|record| record.tagged))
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
