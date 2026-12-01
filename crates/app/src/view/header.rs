use cull_core::{Action, ColorLabel};
use rune::{El, Tx, el, icon, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl, TextInput,
};
use rune_theme_opencode::icons;

use super::marks::{grouped_thousands, label_dot};
use super::sidebar::sidebar_toggle;
use crate::settings::SortOrder;
use crate::state::{State, ViewMode, count_for_filters};
use crate::theme::{self, colors, kit, size, space, type_};

const VIEW_ACTIONS: [Action; 3] = [Action::GridView, Action::SingleView, Action::CompareView];
const LABEL_FILTERS: [(ColorLabel, &str, &str); 5] = [
    (ColorLabel::Red, "filter-red", "Red label"),
    (ColorLabel::Yellow, "filter-yellow", "Yellow label"),
    (ColorLabel::Green, "filter-green", "Green label"),
    (ColorLabel::Blue, "filter-blue", "Blue label"),
    (ColorLabel::Purple, "filter-purple", "Purple label"),
];

pub(super) fn sheet_header(state: &State) -> El {
    row()
        .key("header")
        .w_full()
        .h(size::HEADER)
        .px(size::SHEET_PAD)
        .gap(space::M)
        .center_y()
        .children((!state.settings.panels.sidebar).then(sidebar_toggle))
        .child(breadcrumb(state))
        .child(spacer())
        .children(state.search.open.then(|| search_field(state)))
        .children(filter_pills(state))
        .child(label_filters(state))
        .children(camera_filter(state))
        .child(sort_button(state))
        .child(view_switcher(state))
        .child(metadata_toggle(state))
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
        .min_w(0.0)
        .truncate()
        .on_press_tx(|state: &mut State, transaction: &mut Tx| state.reveal_folder(transaction))
        .key("folder-name");
    row()
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(library)
        .child(text("/").font(type_::CRUMB).color(colors().dim))
        .child(folder)
}

fn crumb_button(label: &'static str, ink: rune::Color) -> El {
    text(label)
        .font(type_::CRUMB)
        .color(ink)
        .role("button")
        .hit()
}

fn search_field(state: &State) -> El {
    let input = TextInput::new(&state.search.edit)
        .label("Search")
        .placeholder("Filename")
        .width(Some(size::SEARCH_FIELD))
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
        .gap(space::XS)
        .center_y()
        .child(el().key("search").child(input))
        .child(close)
}

fn filter_pills(state: &State) -> [El; 3] {
    let counts = count_for_filters(&state.records, &state.placeholders, &state.filter);
    let all = pill("All", Some(counts.in_scope), !state.filter.filters_marks()).on_press_tx(
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter.clear_mark_filters();
            state.refresh_order(transaction);
        },
    );
    let tagged = pill("Tagged", Some(counts.tagged), state.filter.tagged_only).on_press_tx(
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter.tagged_only = !state.filter.tagged_only;
            state.refresh_order(transaction);
        },
    );
    let rated = pill("★ 3+", Some(counts.rated), state.filter.rated_only).on_press_tx(
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter.rated_only = !state.filter.rated_only;
            state.refresh_order(transaction);
        },
    );
    [
        all.build(kit()).key("filter-all"),
        tagged.build(kit()).key("filter-tagged"),
        rated.build(kit()).key("filter-rated"),
    ]
}

fn pill(label: &str, count: Option<usize>, active: bool) -> Button {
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

fn label_filters(state: &State) -> El {
    row()
        .center_y()
        .children(LABEL_FILTERS.map(|(label, key, name)| {
            let dot = el()
                .key(key)
                .size(size::DOT_BUTTON, size::DOT_BUTTON)
                .radius(size::CHIP_RADIUS)
                .center()
                .child(label_dot(label))
                .role("button")
                .label(name)
                .hover_fill(colors().raised)
                .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.filter.toggle_label(label);
                    state.refresh_order(transaction);
                });
            match state.filter.labels.contains(&label) {
                true => dot.fill(colors().hover),
                false => dot,
            }
        }))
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
}

fn view_switcher(state: &State) -> El {
    let selected = match state.view_mode {
        ViewMode::Grid => 0,
        ViewMode::Single { .. } => 1,
        ViewMode::Compare => 2,
    };
    SegmentedControl::new(&["Grid", "Single", "Compare"], Some(selected))
        .label("View")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&action) = VIEW_ACTIONS.get(picked) {
                state.apply(action, transaction);
            }
        })
        .build(theme::segmented_kit())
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
