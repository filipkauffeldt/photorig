use photorig_core::Action;
use photorig_core::path::display_path;
use rune::{Color, El, Icon, ScrollSpec, Tx, col, el, icon, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::glyphs;
use super::marks::grouped_thousands;
use super::name_cut::cut_to;
use super::{cards, uploads_list};
use super::{giving_way_first, greyed_out_without_photos};
use crate::panels::PanelEdge;
use crate::saved_filters::SavedFilter;
use crate::settings::{NameKind, NameTruncation};
use crate::state::{
    ALL_FOLDERS_ROW, Browsing, FOLDER_LIST, Filter, Folder, FolderList, FolderRow, Overlay, Photos,
    State, Uploads, folder_row_key, photo_count_of_every_folder, photo_count_of_row,
};
use crate::theme::{colors, kit, size, space, type_};
use crate::upload::{finished_over_total, sending_fraction};
use crate::view::overlay_scroll::{overlay_scrolled, scrolled_into_margin};

const FOLDER_ROWS_ALWAYS_SHOWN: usize = 3;

struct FolderListParts<'a> {
    photos: &'a Photos,
    folder: &'a Folder,
    folder_list: &'a FolderList,
    folder_name_truncation: NameTruncation,
}

pub(super) fn sidebar(state: &State) -> El {
    let general = &state.settings.general;
    let folder_list = FolderListParts {
        photos: &state.photos,
        folder: &state.folder,
        folder_list: &state.folder_list,
        folder_name_truncation: general.truncation_of(NameKind::Folder),
    };
    let panel = col()
        .key("sidebar")
        .w(state.window.panels.length_of(PanelEdge::Sidebar))
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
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
        .children(navigation(
            &state.overlay.top,
            &state.browsing,
            &state.photos,
            &state.uploads,
            state.uploads_ui.panel_is_open(),
            general.truncation_of(NameKind::File),
        ))
        .children(cards::card_section(
            &state.ingest,
            section_title("Cards", None),
        ))
        .children(folder_section(&folder_list))
        .children(camera_section(
            general.show_cameras_in_sidebar,
            &state.photos,
            state.browsing.filter(),
        ))
        .children(saved_filter_section(
            general.show_filters_in_sidebar,
            &state.settings.saved_filters,
            &state.photos,
            state.browsing.filter(),
        ))
        .child(spacer())
        .child(settings_row(&state.overlay.top));
    overlay_scrolled(panel)
}

pub(super) fn sidebar_toggle() -> El {
    IconButton::new(&icons::SIDEBAR)
        .variant(IconButtonVariant::Ghost)
        .label("Left sidebar")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleLeftSidebar, transaction);
        })
        .build(kit())
        .key("toggle-sidebar")
}

fn navigation(
    overlay: &Overlay,
    browsing: &Browsing,
    photos: &Photos,
    uploads: &Uploads,
    uploads_panel_open: bool,
    upload_file_names: NameTruncation,
) -> [El; 3] {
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
        highlighted(ingest, matches!(overlay, Overlay::Ingest)),
        greyed_out_without_photos(highlighted(search, browsing.search().is_open()), photos),
        uploads_row(uploads, uploads_panel_open, upload_file_names),
    ]
}

fn uploads_row(uploads: &Uploads, panel_is_open: bool, file_names: NameTruncation) -> El {
    let trailing = finished_over_total(uploads).map(dim_mono_count);
    let uploads_entry = navigation_row(&icons::ARROW_UP, "Uploads", trailing)
        .key("nav-uploads")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.uploads_ui.toggle_panel();
        });
    let entry = col()
        .w_full()
        .gap(space::XXS)
        .child(highlighted(uploads_entry, panel_is_open));
    let entry = match sending_fraction(uploads).filter(|_| !panel_is_open) {
        Some(fraction) => entry.child(
            row()
                .w_full()
                .px(space::L)
                .child(cards::progress_line(fraction)),
        ),
        None => entry,
    };
    entry.children(uploads_list::uploads_list(
        uploads,
        panel_is_open,
        file_names,
    ))
}

fn action_row(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    trailing: Option<El>,
    action: Action,
) -> El {
    navigation_row(glyph, label, trailing).key(key).on_press(
        move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(action, transaction);
        },
    )
}

fn settings_row(overlay: &Overlay) -> El {
    let settings = action_row(
        "nav-settings",
        &icons::SETTINGS_GEAR,
        "Settings",
        None,
        Action::OpenSettings,
    );
    highlighted(settings, matches!(overlay, Overlay::Settings(_)))
}

fn folder_section(parts: &FolderListParts) -> Vec<El> {
    let open_button = IconButton::new(&icons::PLUS_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Open folder")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .build(kit())
        .key("open-folder");
    let sample_folder = parts.photos.shows_sample_content().then(|| {
        let current = navigation_row(
            &icons::FOLDER,
            &parts.folder.name,
            Some(photo_count(parts.photos.photo_count())),
        );
        highlighted(current, true)
    });
    std::iter::once(section_title("Folders", Some(open_button)))
        .chain(sample_folder)
        .chain(recent_folder_list(parts))
        .collect()
}

fn recent_folder_list(parts: &FolderListParts) -> Option<El> {
    let all = parts
        .folder_list
        .lists_the_all_row()
        .then(|| all_folders_row(parts));
    let row_count = parts.folder_list.rows().len() + usize::from(all.is_some());
    let rows = (parts.folder_list.rows().iter())
        .enumerate()
        .map(|(position, folder)| recent_folder_row(parts, position, folder));
    let list = col()
        .key(FOLDER_LIST)
        .gap(space::XXS)
        .shrink()
        .min_h(height_of_rows(row_count.min(FOLDER_ROWS_ALWAYS_SHOWN)))
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(all)
        .children(rows);
    (!parts.folder_list.rows().is_empty()).then(|| scrolled_into_margin(list))
}

fn height_of_rows(row_count: usize) -> f32 {
    let gaps_between = row_count.saturating_sub(1) as f32 * space::XXS;
    row_count as f32 * size::NAV_ROW + gaps_between
}

fn all_folders_row(parts: &FolderListParts) -> El {
    let count = (photo_count_of_every_folder(parts.folder, parts.folder_list, parts.photos))
        .map(|count| photo_count(count).key("folder-all-count"));
    let trailing = row()
        .gap(space::S)
        .center_y()
        .children(count)
        .child(close_all_button(parts.folder.shows_all));
    let entry = labelled_row(
        &glyphs::STACKED_FOLDERS,
        text("All").truncate(),
        Some(trailing),
    )
    .key(ALL_FOLDERS_ROW)
    .hover_group()
    .on_press(|state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.view_all_folders(transaction);
    })
    .on_middle_press(|state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.ask_to_close_all();
    })
    .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
        transaction.instant();
        state.menus.open_all_folders_menu(press);
    });
    highlighted(entry, parts.folder.shows_all)
}

fn close_all_button(always_shown: bool) -> El {
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close all")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.ask_to_close_all();
        })
        .build(kit())
        .key("close-folder-all");
    close_button_slot(close, always_shown)
}

fn recent_folder_row(parts: &FolderListParts, position: usize, folder: &FolderRow) -> El {
    let is_current = !parts.folder.shows_all && parts.folder.holds(&folder.path);
    let shown_count = shown_count_of(parts, position, folder);
    let trailing = count_and_close_button(position, folder, shown_count, is_current);
    let open_path = folder.path.clone();
    let middle_path = folder.path.clone();
    let ink = ink_of(folder);
    let entry = inked_row(
        &icons::FOLDER,
        folder_label(parts.folder_name_truncation, position, folder, ink),
        Some(trailing),
        ink,
    )
    .key(folder_row_key(position))
    .help(display_path(&folder.path))
    .hover_group()
    .on_press(move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        let mods = transaction.mods();
        state.click_folder_row(&open_path, mods, transaction);
    })
    .on_middle_press(move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.close_folder(&middle_path, transaction);
    })
    .on_secondary_press(move |state: &mut State, press, transaction: &mut Tx| {
        transaction.instant();
        state.menus.open_folder_menu(position, press);
    });
    indented_under_its_parent(
        highlighted(entry, is_current),
        parts.folder_list.rows(),
        position,
    )
}

fn shown_count_of(parts: &FolderListParts, position: usize, folder: &FolderRow) -> El {
    if folder.is_out_of_reach() {
        return el();
    }
    let count = photo_count_of_row(parts.folder, folder, parts.photos);
    match parts.folder_list.is_scanning_subfolders_of(&folder.path) {
        true => scan_dots_where_the_count_goes(position, count),
        false => count.map_or_else(el, |count| {
            photo_count(count).key(format!("folder{position}-count"))
        }),
    }
}

fn ink_of(folder: &FolderRow) -> Color {
    match folder.is_out_of_reach() {
        true => colors().dim,
        false => colors().muted,
    }
}

fn folder_label(
    folder_name_truncation: NameTruncation,
    position: usize,
    folder: &FolderRow,
    ink: Color,
) -> El {
    let name = text(folder.name.clone()).key(format!("folder{position}-name"));
    let name = cut_to(name, folder_name_truncation).color(ink);
    let unopened = folder.dim_label_prefix();
    if unopened.is_empty() {
        return name;
    }
    let unopened = text(unopened)
        .font(type_::BODY)
        .color(colors().dim)
        .truncate_head();
    let name = name.font(type_::BODY).color(ink);
    row().child(giving_way_first([unopened], name, space::XS))
}

fn indented_under_its_parent(entry: El, rows: &[FolderRow], position: usize) -> El {
    let depth = rows[position].depth();
    if depth == 0 {
        return entry;
    }
    let rows_spanned = rows_up_to_the_sibling_or_parent_above(rows, position);
    entry
        .pl(space::L + depth as f32 * size::FOLDER_INDENT)
        .child(tree_guide(depth, rows_spanned).key(format!("folder-guide{position}")))
}

fn rows_up_to_the_sibling_or_parent_above(rows: &[FolderRow], position: usize) -> usize {
    let depth = rows[position].depth();
    let deeper_rows_between = (rows[..position].iter().rev())
        .take_while(|above| above.depth() > depth)
        .count();
    deeper_rows_between + 1
}

fn tree_guide(depth: usize, rows_spanned: usize) -> El {
    let row_pitch = size::NAV_ROW + space::XXS;
    let under_the_parent_icon =
        space::L + (depth - 1) as f32 * size::FOLDER_INDENT + size::ICON / 2.0;
    let elbow_height = size::NAV_ROW / 2.0;
    let rise = elbow_height + space::XXS + (rows_spanned - 1) as f32 * row_pitch;
    el().pin(
        Some(under_the_parent_icon),
        Some(elbow_height - rise),
        None,
        None,
    )
    .size(size::TREE_ELBOW, rise)
    .border_sides(
        [0.0, 0.0, size::HAIRLINE, size::HAIRLINE],
        colors().line_strong,
    )
    .corners([0.0, 0.0, 0.0, size::TREE_RADIUS])
}

fn scan_dots_where_the_count_goes(position: usize, count: Option<usize>) -> El {
    let dots = row()
        .key(format!("folder{position}-scanning"))
        .justify_end()
        .center_y()
        .child(text("…").font(type_::MONO).color(colors().dim));
    let Some(count) = count else {
        return dots;
    };
    let hidden_count_keeping_the_width = photo_count(count)
        .key(format!("folder{position}-count"))
        .opacity(0.0);
    let dots_over_it = dots.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    row()
        .child(hidden_count_keeping_the_width)
        .child(dots_over_it)
}

fn count_and_close_button(
    position: usize,
    folder: &FolderRow,
    shown_count: El,
    always_shown: bool,
) -> El {
    let path = folder.path.clone();
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close folder")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_folder(&path, transaction);
        })
        .build(kit())
        .key(format!("close-folder{position}"));
    row()
        .gap(space::S)
        .center_y()
        .child(shown_count)
        .child(close_button_slot(close, always_shown))
}

fn close_button_slot(close: El, always_shown: bool) -> El {
    let close = match always_shown {
        true => close,
        false => close.group_opacity(0.0, 1.0),
    };
    el().w(size::FOLDER_CLOSE)
        .h(size::FOLDER_CLOSE)
        .center()
        .child(close)
}

fn camera_section(show_cameras: bool, photos: &Photos, filter: &Filter) -> Vec<El> {
    if !show_cameras {
        return Vec::new();
    }
    let cameras = &photos.counts().by_camera;
    if cameras.is_empty() {
        return Vec::new();
    }
    let rows = cameras
        .iter()
        .enumerate()
        .map(|(position, (model, &count))| {
            let chosen = filter.camera.as_deref() == Some(model.as_str());
            let camera = model.clone();
            let entry = navigation_row(&icons::PHOTO, model, Some(photo_count(count)))
                .key(format!("camera{position}"))
                .on_press(move |state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.toggle_camera_filter(&camera, transaction);
                });
            highlighted(entry, chosen)
        });
    std::iter::once(section_title("Cameras", None))
        .chain(rows)
        .collect()
}

fn saved_filter_section(
    show_filters: bool,
    saved_filters: &[SavedFilter],
    photos: &Photos,
    filter: &Filter,
) -> Vec<El> {
    if !show_filters || saved_filters.is_empty() {
        return Vec::new();
    }
    let rows = saved_filters.iter().enumerate().map(|(position, saved)| {
        let chosen = saved.matches_active(filter);
        let count = (photos.counts().by_saved_filter.get(position))
            .copied()
            .unwrap_or_default();
        let entry = navigation_row(&glyphs::FILTER, &saved.name, Some(photo_count(count)))
            .key(format!("saved-filter{position}"))
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.apply_saved_filter(position, transaction);
            });
        highlighted(entry, chosen)
    });
    std::iter::once(section_title("Filters", None))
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
    labelled_row(glyph, text(label.to_owned()).truncate(), trailing)
}

fn labelled_row(glyph: &'static Icon, label: El, trailing: Option<El>) -> El {
    inked_row(glyph, label, trailing, colors().muted)
}

fn inked_row(glyph: &'static Icon, label: El, trailing: Option<El>, ink: Color) -> El {
    row()
        .w_full()
        .h(size::NAV_ROW)
        .pl(space::L)
        .pr(space::L)
        .gap(space::L)
        .radius(size::NAV_RADIUS)
        .center_y()
        .child(icon(glyph, size::ICON).color(ink))
        .child(label.grow(1.0).min_w(0.0).font(type_::BODY).color(ink))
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

fn dim_mono_count(content: String) -> El {
    text(content).font(type_::MONO).color(colors().dim)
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
