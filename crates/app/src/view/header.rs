use photorig_core::Action;
use photorig_core::path::display_path;
use rune::{Beat, Easing, El, Icon, Sequence, Tx, el, icon, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl, TextInput,
};
use rune_theme_opencode::icons;

use super::folded_filters::filter_button;
use super::glyphs;
use super::mark_filters::mark_filters;
use super::marks::grouped_thousands;
use super::name_cut::cut_name;
use super::sidebar::sidebar_toggle;
use super::{giving_way_first, greyed_out_without_photos};
use crate::settings::NameKind;
use crate::state::{Crumb, State, ViewMode};
use crate::theme::{self, colors, kit, size, space, type_};

pub(super) const SORT_MENU_ANCHOR: &str = "sort-menu-trigger";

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
    let [filters, sort] = filters_and_sort(state);
    let controls = [filters, sort, view_switcher(state), metadata_toggle(state)];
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
        .children((!state.settings.panels.sidebar).then(sidebar_toggle_slot))
        .child(title_area(state))
        .children(controls.map(|control| greyed_out_without_photos(control, &state.photos)))
}

fn sidebar_toggle_slot() -> El {
    row()
        .w(size::HEADER_SIDEBAR_TOGGLE)
        .justify_center()
        .child(sidebar_toggle())
}

fn filters_and_sort(state: &State) -> [El; 2] {
    match state.header_folds_its_filters() {
        true => [
            filter_button(state.browsing.filter(), &state.overlay),
            sort_icon_button(state),
        ],
        false => [
            mark_filters(&state.photos, state.browsing.filter()),
            sort_button(state),
        ],
    }
}

fn title_area(state: &State) -> El {
    let title = match state.browsing.search().is_open() {
        true => search_field(state),
        false => breadcrumb(state),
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
        .children(sent_filter(state))
        .children(camera_filter(state))
}

fn breadcrumb(state: &State) -> El {
    let library = crumb_button("Library", colors().muted)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .key("library");
    let folder = text(state.folder.name.clone())
        .font(type_::CRUMB)
        .color(colors().text);
    let folder = cut_name(folder, NameKind::Folder, state)
        .on_press(|state: &mut State, transaction: &mut Tx| state.reveal_folder(transaction))
        .key("folder-name");
    let folder = match state.folder.members.as_slice() {
        [] => folder,
        members => folder.help(
            (members.iter().map(|path| display_path(path)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    };
    let ancestors = state.folders_above_the_open_folder();
    let open_folder =
        (!state.library_is_empty()).then(|| trail_to_the_open_folder(state, ancestors, folder));
    row()
        .key("breadcrumb")
        .shrink()
        .min_w(size::BREADCRUMB_MIN)
        .clip_rounded(0.0)
        .gap(space::M)
        .center_y()
        .child(library)
        .children(open_folder)
}

fn trail_to_the_open_folder(state: &State, ancestors: Vec<Crumb>, folder_name: El) -> El {
    let folder_slot = row().max_w(size::CRUMB_FOLDER).shrink().child(folder_name);
    let tail = row()
        .shrink()
        .gap(space::M)
        .center_y()
        .child(separator())
        .child(folder_slot)
        .child(refresh_button(state));
    if ancestors.is_empty() {
        return tail;
    }
    let ancestors = (ancestors.into_iter().enumerate())
        .flat_map(|(position, crumb)| [separator(), ancestor_crumb(state, position, crumb)]);
    giving_way_first(ancestors, tail, space::M)
}

const REFRESH_TURN: &[Beat] = &[
    Beat::new(0.0).rotate(0.0),
    Beat::new(size::REFRESH_TURN_SECONDS as f64)
        .rotate(std::f32::consts::TAU)
        .easing(Easing::EASE_IN_OUT),
];

fn refresh_button(state: &State) -> El {
    let ink = match state.is_refreshing_folder() {
        true => colors().text,
        false => colors().muted,
    };
    let turns = state.refresh_turns();
    let refresh_icon = icon(&icons::REFRESH, size::ICON).color(ink);
    let turning_icon = match state.refresh_turn_is_playing() {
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
    text("/").font(type_::CRUMB).color(colors().dim)
}

fn ancestor_crumb(state: &State, position: usize, crumb: Crumb) -> El {
    let path = crumb.path;
    let full_path = display_path(&path);
    let name = crumb_button(crumb.name, colors().muted).min_w(0.0);
    cut_name(name, NameKind::Folder, state)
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

fn search_field(state: &State) -> El {
    let input = TextInput::new(state.browsing.search().edit())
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

pub(super) fn pill(label: &str, count: Option<usize>, active: bool) -> Button {
    let ink = if active {
        colors().text
    } else {
        colors().muted
    };
    let shown = label.to_owned();
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .pressed(active)
        .label_with(move |style, _| {
            row()
                .gap(space::S)
                .center_y()
                .child(text(shown).font(style).color(ink))
                .children(count.map(|count| {
                    text(grouped_thousands(count))
                        .font(type_::MONO)
                        .color(colors().dim)
                }))
        })
}

fn sent_filter(state: &State) -> Option<El> {
    if !state.browsing.filter().filters_sent() {
        return None;
    }
    let chip = removable_pill(state.browsing.filter().sent.name())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.clear_sent_filter(transaction);
        })
        .build(kit());
    Some(chip.key("filter-sent").shrink())
}

fn camera_filter(state: &State) -> Option<El> {
    let camera = state.browsing.filter().camera.as_ref()?;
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
    Button::new(format!("{name} ✕"))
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
                .child(text("✕").font(style).color(colors().text))
        })
}

fn sort_button(state: &State) -> El {
    let button = pill(state.settings.general.sort.name(), None, false)
        .expanded(state.menus.sort_menu_is_open())
        .on_press(open_sort_menu)
        .build(kit())
        .key("sort")
        .w(size::SORT_BUTTON);
    sort_menu_anchor(button)
}

fn sort_icon_button(state: &State) -> El {
    let button = IconButton::new(&glyphs::SORT)
        .variant(IconButtonVariant::GhostMuted)
        .label("Sort")
        .help(state.settings.general.sort.name())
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

fn view_switcher(state: &State) -> El {
    let selected = match state.browsing.view_mode() {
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

fn metadata_toggle(state: &State) -> El {
    let ink = match state.settings.panels.metadata {
        true => colors().text,
        false => colors().dim,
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
