use photorig_core::Action;
use photorig_core::path::display_path;
use rune::{
    Beat, Easing, El, Icon, Sequence, TextEdit, TextStyle, Tx, el, icon, row, spacer, text,
};
use rune_kit::{
    Button, ButtonMetrics, ButtonVariant, ControlSize, IconButton, IconButtonVariant,
    SegmentedControl, TextInput,
};
use rune_theme_opencode::icons;

use super::folded_filters::filter_button;
use super::glyphs;
use super::mark_filters::mark_filters;
use super::name_cut::cut_to;
use super::sidebar::sidebar_toggle;
use super::{giving_way_first, greyed_out_without_photos};
use crate::settings::{NameTruncation, Sorting};
use crate::state::{
    Browsing, Crumb, Filter, Folder, FolderList, Photos, Refresh, State, ViewMode,
    folders_above_the_open_folder, header_folds_its_filters, header_shortens_its_sort,
    library_is_empty,
};
use crate::theme::{self, colors, kit, size, space, type_};

pub(super) const SORT_MENU_ANCHOR: &str = "sort-menu-trigger";
const LIBRARY_CRUMB: &str = "Library";
const CRUMB_SEPARATOR: &str = "/";
const PILL_REMOVE: &str = "✕";

struct ViewSegment {
    name: &'static str,
    glyph: &'static Icon,
    action: Action,
}

const VIEW_SEGMENTS: [ViewSegment; 3] = [
    ViewSegment {
        name: "Grid",
        glyph: &glyphs::GRID,
        action: Action::GridView,
    },
    ViewSegment {
        name: "Single",
        glyph: &glyphs::SINGLE,
        action: Action::SingleView,
    },
    ViewSegment {
        name: "Compare",
        glyph: &glyphs::COMPARE,
        action: Action::CompareView,
    },
];

pub(super) fn sheet_header(state: &State) -> El {
    let general = &state.settings.general;
    let panels = &state.window.panels;
    let header_width = state.window.header_width();
    let filters = match header_folds_its_filters(header_width, panels.sidebar) {
        true => filter_button(state.browsing.filter(), &state.overlay.top),
        false => mark_filters(&state.photos, state.browsing.filter(), &state.overlay.top),
    };
    let title_width = whole_title_width(&state.folder, state.browsing.filter());
    let sort = match header_shortens_its_sort(header_width, panels.sidebar, title_width) {
        true => sort_icon_button(general.sorting()),
        false => sort_button(general.sorting(), state.menus.sort_menu_is_open()),
    };
    let controls = [
        filters,
        sort,
        view_switcher(state.browsing.view_mode()),
        metadata_toggle(panels.metadata),
    ];
    row()
        .key("header")
        .w_full()
        .h(size::HEADER)
        .px(size::SHEET_PAD)
        .gap(space::M)
        .center_y()
        .on_layout_tx(|state: &mut State, rect, transaction: &mut Tx| {
            transaction.instant();
            state.resize_header(rect[2]);
        })
        .children((!panels.sidebar).then(sidebar_toggle_slot))
        .child(title_area(
            &state.browsing,
            &state.folder,
            &state.folder_list,
            &state.photos,
            &state.refresh,
            general.folder_name_truncation,
        ))
        .children(controls.map(|control| greyed_out_without_photos(control, &state.photos)))
}

fn sidebar_toggle_slot() -> El {
    row()
        .w(size::HEADER_SIDEBAR_TOGGLE)
        .justify_center()
        .child(sidebar_toggle())
}

// Leaves out the ancestor folders, which give way first, and the search field, which shrinks.
fn whole_title_width(folder: &Folder, filter: &Filter) -> f32 {
    let chips = [
        filter
            .filters_sent()
            .then(|| pill_width(filter.sent.name())),
        (filter.camera.as_deref()).map(|camera| pill_width(camera).max(size::CAMERA_CHIP_MIN)),
    ];
    let chips_and_gaps: f32 = chips.iter().flatten().map(|chip| space::M + chip).sum();
    breadcrumb_width(&folder.name) + space::M + chips_and_gaps
}

fn breadcrumb_width(folder_name: &str) -> f32 {
    let folder_name_width = text_width(folder_name, type_::CRUMB).min(size::CRUMB_FOLDER);
    let parts = [
        text_width(LIBRARY_CRUMB, type_::CRUMB),
        text_width(CRUMB_SEPARATOR, type_::CRUMB),
        folder_name_width,
        size::REFRESH_BUTTON,
    ];
    let gaps = (parts.len() - 1) as f32 * space::M;
    (parts.iter().sum::<f32>() + gaps).max(size::BREADCRUMB_MIN)
}

fn pill_width(name: &str) -> f32 {
    let font = kit().ty.ui_medium;
    let padding = ButtonMetrics::kit(kit()).regular.padding_x;
    text_width(name, font) + space::S + text_width(PILL_REMOVE, font) + 2.0 * padding
}

fn text_width(content: &str, style: TextStyle) -> f32 {
    rune::text::measure(content, &[], style, None).0
}

fn title_area(
    browsing: &Browsing,
    folder: &Folder,
    folder_list: &FolderList,
    photos: &Photos,
    refresh: &Refresh,
    folder_name_truncation: NameTruncation,
) -> El {
    let title = match browsing.search().is_open() {
        true => search_field(browsing.search().edit()),
        false => breadcrumb(folder, folder_list, photos, refresh, folder_name_truncation),
    };
    row()
        .grow(1.0)
        .shrink()
        .h_full()
        .gap(space::M)
        .center_y()
        .clip_rounded(0.0)
        .child(title)
        .child(spacer())
        .children(sent_filter(browsing.filter()))
        .children(camera_filter(browsing.filter()))
}

fn breadcrumb(
    folder: &Folder,
    folder_list: &FolderList,
    photos: &Photos,
    refresh: &Refresh,
    folder_name_truncation: NameTruncation,
) -> El {
    let library = crumb_button(LIBRARY_CRUMB, colors().muted)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .key("library");
    let folder_name = text(folder.name.clone())
        .font(type_::CRUMB)
        .color(colors().text);
    let folder_name = cut_to(folder_name, folder_name_truncation)
        .on_press(|state: &mut State, transaction: &mut Tx| state.reveal_folder(transaction))
        .key("folder-name");
    let folder_name = match folder.members.as_slice() {
        [] => folder_name,
        members => folder_name.help(
            (members.iter().map(|path| display_path(path)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    };
    let ancestors = folders_above_the_open_folder(folder, folder_list);
    let open_folder_crumb = (!library_is_empty(folder, photos))
        .then(|| trail_to_the_open_folder(refresh, folder_name_truncation, ancestors, folder_name));
    row()
        .key("breadcrumb")
        .shrink()
        .min_w(size::BREADCRUMB_MIN)
        .clip_rounded(0.0)
        .gap(space::M)
        .center_y()
        .child(library)
        .children(open_folder_crumb)
}

fn trail_to_the_open_folder(
    refresh: &Refresh,
    folder_name_truncation: NameTruncation,
    ancestors: Vec<Crumb>,
    folder_name: El,
) -> El {
    let folder_slot = row().max_w(size::CRUMB_FOLDER).shrink().child(folder_name);
    let tail = row()
        .shrink()
        .gap(space::M)
        .center_y()
        .child(separator())
        .child(folder_slot)
        .child(refresh_button(refresh));
    if ancestors.is_empty() {
        return tail;
    }
    let ancestors = (ancestors.into_iter().enumerate()).flat_map(|(position, crumb)| {
        [
            separator(),
            ancestor_crumb(folder_name_truncation, position, crumb),
        ]
    });
    giving_way_first(ancestors, tail, space::M)
}

const REFRESH_TURN: &[Beat] = &[
    Beat::new(0.0).rotate(0.0),
    Beat::new(size::REFRESH_TURN_SECONDS as f64)
        .rotate(std::f32::consts::TAU)
        .easing(Easing::EASE_IN_OUT),
];

fn refresh_button(refresh: &Refresh) -> El {
    let ink = match refresh.is_running() {
        true => colors().text,
        false => colors().muted,
    };
    let turns = refresh.turns();
    let refresh_icon = icon(&icons::REFRESH, size::ICON).color(ink);
    let turning_icon = match refresh.turn_is_playing() {
        false => refresh_icon,
        true => el()
            .key(format!("refresh-turn{turns}"))
            .center()
            .child(refresh_icon)
            .sequence(Sequence::new(REFRESH_TURN).release()),
    };
    el().key("refresh-folder")
        .size(size::REFRESH_BUTTON, size::REFRESH_BUTTON)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(turning_icon)
        .role("button")
        .label("Refresh")
        .hover_fill(colors().raised)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            state.apply(Action::RefreshFolder, transaction);
        })
}

fn separator() -> El {
    text(CRUMB_SEPARATOR).font(type_::CRUMB).color(colors().dim)
}

fn ancestor_crumb(folder_name_truncation: NameTruncation, position: usize, crumb: Crumb) -> El {
    let path = crumb.path;
    let full_path = display_path(&path);
    let name = crumb_button(crumb.name, colors().muted).min_w(0.0);
    cut_to(name, folder_name_truncation)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_folder(&path, transaction);
        })
        .key(format!("crumb{position}"))
        .help(full_path)
}

fn crumb_button(label: impl Into<String>, ink: rune::Color) -> El {
    text(label.into())
        .font(type_::CRUMB)
        .color(ink)
        .role("button")
        .hit()
}

fn search_field(edit: &TextEdit) -> El {
    let input = TextInput::new(edit)
        .label("Search")
        .placeholder("Name, caption, keywords")
        .width(None)
        .on_edit(|state: &mut State| state.browsing.search_field_mut())
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter_by_search_field(transaction);
        })
        .on_submit(|_: &mut State, transaction: &mut Tx| transaction.blur())
        .build(kit());
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close search")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_search(transaction);
        })
        .build(kit())
        .key("close-search");
    row()
        .shrink()
        .gap(space::XS)
        .center_y()
        .child(
            el().key("search")
                .w(size::SEARCH_FIELD)
                .shrink()
                .child(input),
        )
        .child(close)
}

fn sent_filter(filter: &Filter) -> Option<El> {
    if !filter.filters_sent() {
        return None;
    }
    let chip = removable_pill(filter.sent.name())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.clear_sent_filter(transaction);
        })
        .build(kit());
    Some(chip.key("filter-sent").shrink())
}

fn camera_filter(filter: &Filter) -> Option<El> {
    let camera = filter.camera.as_ref()?;
    let chip = removable_pill(camera)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.clear_camera_filter(transaction);
        })
        .build(kit());
    Some(
        chip.key("filter-camera")
            .shrink()
            .min_w(size::CAMERA_CHIP_MIN),
    )
}

fn removable_pill(name: &str) -> Button {
    let shown = name.to_owned();
    Button::new(format!("{name} {PILL_REMOVE}"))
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .pressed(true)
        .help(name)
        .label_with(move |style, _| {
            row()
                .shrink()
                .min_w(0.0)
                .gap(space::S)
                .center_y()
                .child(
                    text(shown)
                        .font(style)
                        .color(colors().text)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(text(PILL_REMOVE).font(style).color(colors().text))
        })
}

fn sort_label(sorting: Sorting) -> String {
    let name = sorting.order.name();
    match sorting.reversed {
        true => format!("{name}, reversed"),
        false => name.to_owned(),
    }
}

fn sort_button(sorting: Sorting, sort_menu_is_open: bool) -> El {
    let ink = colors().muted;
    let name = sorting.order.name();
    let reversed = sorting.reversed;
    let button = Button::new(sort_label(sorting))
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .expanded(sort_menu_is_open)
        .label_with(move |style, _| {
            row()
                .gap(space::XS)
                .center_y()
                .child(text(name).font(style).color(ink))
                .children(reversed.then(|| {
                    icon(&glyphs::ARROW_DOWN, size::SORT_ARROW)
                        .color(ink)
                        .key("sort-reversed")
                }))
        })
        .on_press(open_sort_menu)
        .build(kit())
        .key("sort")
        .w(size::SORT_BUTTON);
    sort_menu_anchor(button)
}

fn sort_icon_button(sorting: Sorting) -> El {
    let button = IconButton::new(&glyphs::SORT)
        .variant(IconButtonVariant::GhostMuted)
        .label("Sort")
        .side(size::SORT_ICON_BUTTON)
        .help(sort_label(sorting))
        .on_press(open_sort_menu)
        .build(kit())
        .key("sort");
    sort_menu_anchor(button)
}

fn sort_menu_anchor(button: El) -> El {
    row().key(SORT_MENU_ANCHOR).child(button)
}

fn open_sort_menu(state: &mut State, transaction: &mut Tx) {
    state.open_sort_menu(transaction);
}

fn view_switcher(view_mode: ViewMode) -> El {
    let selected = match view_mode {
        ViewMode::Grid => 0,
        ViewMode::Single { .. } => 1,
        ViewMode::Compare { .. } => 2,
    };
    let unnamed = SegmentedControl::new(&[""; VIEW_SEGMENTS.len()], Some(selected));
    let switcher = VIEW_SEGMENTS
        .iter()
        .enumerate()
        .fold(unnamed, |switcher, (position, segment)| {
            switcher
                .icon(position, segment.glyph)
                .help(position, segment.name)
        })
        .label("View")
        .width(Some(size::VIEW_SWITCHER))
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(segment) = VIEW_SEGMENTS.get(picked) {
                state.apply(segment.action, transaction);
            }
        })
        .build(theme::segmented_kit());
    row().key("view-switcher").child(switcher)
}

fn metadata_toggle(metadata_panel_is_shown: bool) -> El {
    let ink = match metadata_panel_is_shown {
        true => colors().text,
        false => colors().line_dim,
    };
    el().key("toggle-metadata")
        .size(size::DOT_BUTTON, size::DOT_BUTTON)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(icon(&icons::LAYOUT_RIGHT, size::ICON).color(ink))
        .role("button")
        .label("Metadata panel")
        .hover_fill(colors().raised)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleMetadataSidebar, transaction);
        })
}
