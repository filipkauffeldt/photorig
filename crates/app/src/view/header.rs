use cull_core::Action;
use cull_core::path::display_path;
use rune::{El, Tx, el, icon, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl, TextInput,
};
use rune_theme_opencode::icons;

use super::mark_filters::mark_filters;
use super::marks::grouped_thousands;
use super::sidebar::sidebar_toggle;
use super::{giving_way_first, greyed_out_without_photos};
use crate::settings::SortOrder;
use crate::state::{Crumb, State, ViewMode};
use crate::theme::{self, colors, kit, size, space, type_};

const VIEW_ACTIONS: [Action; 3] = [Action::GridView, Action::SingleView, Action::CompareView];
pub(super) fn sheet_header(state: &State) -> El {
    row()
        .key("header")
        .w_full()
        .h(size::HEADER)
        .px(size::SHEET_PAD)
        .gap(space::M)
        .center_y()
        .children((!state.settings.panels.sidebar).then(sidebar_toggle))
        .child(title_area(state))
        .children(
            [
                mark_filters(state),
                sort_button(state),
                view_switcher(state),
                metadata_toggle(state),
            ]
            .map(|control| greyed_out_without_photos(control, state)),
        )
}

fn title_area(state: &State) -> El {
    let title = match state.search.open {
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
        .children(camera_filter(state))
}

fn breadcrumb(state: &State) -> El {
    let library = crumb_button("Library", colors().muted)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_folder(transaction);
        })
        .key("library");
    let folder = text(state.folder.name.clone())
        .font(type_::CRUMB)
        .color(colors().text)
        .truncate()
        .on_press_tx(|state: &mut State, transaction: &mut Tx| state.reveal_folder(transaction))
        .key("folder-name");
    let folder = match &state.folder.path {
        Some(path) => folder.help(display_path(path)),
        None => folder,
    };
    let ancestors = state.folders_above_the_open_folder();
    let open_folder =
        (!state.library_is_empty()).then(|| trail_to_the_open_folder(ancestors, folder));
    row()
        .key("breadcrumb")
        .shrink()
        .min_w(0.0)
        .clip_rounded(0.0)
        .gap(space::M)
        .center_y()
        .child(library)
        .children(open_folder)
}

fn trail_to_the_open_folder(ancestors: Vec<Crumb>, folder_name: El) -> El {
    let folder_slot = row().max_w(size::CRUMB_FOLDER).shrink().child(folder_name);
    let tail = row()
        .shrink()
        .gap(space::M)
        .center_y()
        .child(separator())
        .child(folder_slot);
    if ancestors.is_empty() {
        return tail;
    }
    let ancestors = (ancestors.into_iter().enumerate())
        .flat_map(|(position, crumb)| [separator(), ancestor_crumb(position, crumb)]);
    giving_way_first(ancestors, tail, space::M)
}

fn separator() -> El {
    text("/").font(type_::CRUMB).color(colors().dim)
}

fn ancestor_crumb(position: usize, crumb: Crumb) -> El {
    let path = crumb.path;
    let full_path = display_path(&path);
    crumb_button(crumb.name, colors().muted)
        .min_w(0.0)
        .truncate()
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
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
    let input = TextInput::new(&state.search.edit)
        .label("Search")
        .placeholder("Name, caption, keywords")
        .width(None)
        .on_edit(|state: &mut State| &mut state.search.edit)
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter_by_search_field(transaction);
        })
        .on_submit(|_: &mut State, transaction: &mut Tx| transaction.blur())
        .build(kit());
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close search")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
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

fn camera_filter(state: &State) -> Option<El> {
    let camera = state.filter.camera.as_ref()?;
    let chip = pill(&format!("{camera} ✕"), None, true)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter.camera = None;
            state.refresh_order(transaction);
        })
        .build(kit());
    Some(chip.key("filter-camera"))
}

fn sort_button(state: &State) -> El {
    let label = match state.settings.general.sort {
        SortOrder::CaptureTime => "Capture time",
        SortOrder::Filename => "Filename",
    };
    pill(label, None, false)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_sort(transaction);
        })
        .build(kit())
        .key("sort")
        .w(size::SORT_BUTTON)
}

fn view_switcher(state: &State) -> El {
    let selected = match state.view_mode {
        ViewMode::Grid => 0,
        ViewMode::Single { .. } => 1,
        ViewMode::Compare => 2,
    };
    let switcher = SegmentedControl::new(&["Grid", "Single", "Compare"], Some(selected))
        .label("View")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&action) = VIEW_ACTIONS.get(picked) {
                state.apply(action, transaction);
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
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ToggleMetadataSidebar, transaction);
        })
}
