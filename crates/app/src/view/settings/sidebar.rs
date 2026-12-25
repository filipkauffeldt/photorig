use rune::{El, Icon, Tx, col, el, icon, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, SegmentedControl, Select,
    SelectAppearance, Switch, TextInput,
};
use rune_theme_opencode::icons;

use super::display::section;
use crate::saved_filters::{SavedFilter, SentFilter};
use crate::settings::Settings;
use crate::state::{
    LabelOption, MarkFilter, Photos, SettingsWindow, State, TagOption, filterable_ratings,
};
use crate::theme::{self, colors, kit, size, space, type_};
use crate::view::glyphs;
use crate::view::mark_filters::{
    label_key_and_name, label_mark, rating_key_and_name, rating_option_mark,
};
use crate::view::marks::{grouped_thousands, tag_flag};
use crate::view::stops::{ringed, segment_stops, switch_stop, typing_stop};

const PREVIEW_ROWS_SHOWN: usize = 3;
const ANY_CAMERA: &str = "Any";
const SAMPLE_CAMERAS: [(&str, usize); 2] = [("NIKON D5", 219), ("NIKON Z 6", 75)];
const SAMPLE_FILTERS: [(&str, usize); 2] = [("Picks", 34), ("To send", 12)];

pub(super) fn sidebar_section(
    photos: &Photos,
    settings: &Settings,
    window: &SettingsWindow,
    popups: &mut Vec<El>,
) -> El {
    let filters = (settings.saved_filters.iter().enumerate())
        .map(|(position, saved)| saved_filter_row(window, position, saved));
    section("Sidebar")
        .child(sidebar_preview(photos, settings))
        .child(saved_filters_header())
        .children(filters)
        .children(filter_editor(photos, window, popups))
}

fn sidebar_preview(photos: &Photos, settings: &Settings) -> El {
    let cameras_shown = settings.general.show_cameras_in_sidebar;
    let filters_shown = settings.general.show_filters_in_sidebar;
    let cameras = preview_group(
        "sidebar-preview-cameras",
        "Cameras",
        "cameras-switch",
        cameras_shown,
        State::toggle_cameras_in_sidebar,
        camera_preview_rows(photos, cameras_shown),
    );
    let filters = preview_group(
        "sidebar-preview-filters",
        "Filters",
        "filters-switch",
        filters_shown,
        State::toggle_filters_in_sidebar,
        filter_preview_rows(photos, settings, filters_shown),
    );
    col()
        .key("sidebar-preview")
        .w(size::INFO_PREVIEW)
        .px(space::L)
        .py(space::S)
        .gap(space::XS)
        .fill(colors().base)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::INFO_PREVIEW_RADIUS)
        .child(cameras)
        .child(el().w_full().h(size::HAIRLINE).fill(colors().line))
        .child(filters)
}

fn preview_group(
    key: &'static str,
    title: &'static str,
    switch_key: &'static str,
    showing: bool,
    toggle: fn(&mut State),
    rows: Vec<El>,
) -> El {
    let heading = text(title).font(type_::SECONDARY).color(colors().dim);
    let heading = faded_when_hidden(heading, showing);
    let switch = Switch::new(showing).label(title).hide_label();
    let switch = switch_stop(
        switch_key,
        switch,
        move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            toggle(state);
        },
    );
    let header = row()
        .w_full()
        .h(size::INFO_PREVIEW_ROW)
        .center_y()
        .child(heading)
        .child(spacer())
        .child(switch);
    let list = faded_when_hidden(col().w_full().gap(space::XXS).children(rows), showing).inert();
    col().key(key).w_full().child(header).child(list)
}

fn camera_preview_rows(photos: &Photos, showing: bool) -> Vec<El> {
    match photos.counts().by_camera.is_empty() {
        true => SAMPLE_CAMERAS
            .into_iter()
            .map(|(model, count)| preview_entry(&icons::PHOTO, model, count, !showing))
            .collect(),
        false => (photos.counts().by_camera.iter().take(PREVIEW_ROWS_SHOWN))
            .map(|(model, &count)| preview_entry(&icons::PHOTO, model, count, !showing))
            .collect(),
    }
}

fn filter_preview_rows(photos: &Photos, settings: &Settings, showing: bool) -> Vec<El> {
    match settings.saved_filters.is_empty() {
        true => SAMPLE_FILTERS
            .into_iter()
            .map(|(name, count)| preview_entry(&glyphs::FILTER, name, count, !showing))
            .collect(),
        false => (settings.saved_filters.iter().enumerate())
            .take(PREVIEW_ROWS_SHOWN)
            .map(|(position, saved)| {
                let count = (photos.counts().by_saved_filter.get(position))
                    .copied()
                    .unwrap_or_default();
                preview_entry(&glyphs::FILTER, &saved.name, count, !showing)
            })
            .collect(),
    }
}

fn preview_entry(glyph: &'static Icon, label: &str, count: usize, struck: bool) -> El {
    let name = text(label.to_owned())
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::BODY)
        .color(colors().muted);
    let name = match struck {
        true => name.strike(0, label.len(), Some(colors().muted)),
        false => name,
    };
    let count_text = grouped_thousands(count);
    let count = text(count_text.clone())
        .font(type_::MONO)
        .color(colors().dim);
    let count = match struck {
        true => count.strike(0, count_text.len(), Some(colors().dim)),
        false => count,
    };
    row()
        .w_full()
        .h(size::INFO_PREVIEW_ROW)
        .gap(space::L)
        .center_y()
        .child(icon(glyph, size::ICON).color(colors().muted))
        .child(name)
        .child(count)
}

fn faded_when_hidden(element: El, showing: bool) -> El {
    match showing {
        true => element,
        false => element.opacity(size::UNCHECKED),
    }
}

fn saved_filters_header() -> El {
    let add = Button::new("Add")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_new_saved_filter();
            transaction.scroll_into_view("saved-filter-editor");
        })
        .build(kit())
        .key("saved-filter-add");
    row()
        .w(size::INFO_PREVIEW)
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(
            text("Saved filters")
                .font(type_::BODY)
                .color(colors().muted),
        )
        .child(spacer())
        .child(add)
}

fn saved_filter_row(window: &SettingsWindow, position: usize, saved: &SavedFilter) -> El {
    let editing_this = window.saved_filter_editor.open
        && window.saved_filter_editor.editing_index == Some(position);
    let edit = IconButton::new(&icons::PENCIL_LINE)
        .variant(IconButtonVariant::Ghost)
        .label("Edit filter")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_editing_saved_filter(position);
            transaction.scroll_into_view("saved-filter-editor");
        })
        .build(kit())
        .key(format!("saved-filter-edit{position}"));
    let remove = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Remove filter")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_saved_filter(position);
        })
        .build(kit())
        .key(format!("saved-filter-remove{position}"));
    let summary_ink = match editing_this {
        true => colors().text,
        false => colors().dim,
    };
    row()
        .key(format!("saved-filter-row{position}"))
        .w(size::INFO_PREVIEW)
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            text(saved.name.clone())
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(
            text(saved.summary())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::MONO)
                .color(summary_ink),
        )
        .child(edit)
        .child(remove)
}

fn filter_editor(photos: &Photos, window: &SettingsWindow, popups: &mut Vec<El>) -> Option<El> {
    if !window.saved_filter_editor.open {
        return None;
    }
    Some(
        col()
            .key("saved-filter-editor")
            .w(size::INFO_PREVIEW)
            .px(space::L)
            .py(space::L)
            .gap(space::M)
            .fill(colors().base)
            .border(size::HAIRLINE, colors().line_strong)
            .radius(size::INFO_PREVIEW_RADIUS)
            .child(editor_row("Name", name_field(window)))
            .child(editor_row("Tags", draft_tag_options(window)))
            .child(editor_row("Stars", draft_star_options(window)))
            .child(editor_row("Labels", draft_label_options(window)))
            .child(editor_row("Sent", sent_choice(window)))
            .child(editor_row("Camera", camera_choice(photos, window, popups)))
            .child(editor_row("Search", search_field(window)))
            .children(draft_details(window).map(|details| editor_row("More", details)))
            .child(editor_buttons()),
    )
}

fn editor_row(name: &'static str, control: El) -> El {
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::SAVED_FILTER_LABEL)
                .child(text(name).font(type_::BODY).color(colors().muted)),
        )
        .child(control)
}

fn name_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.saved_filter_editor.draft.name)
        .label("Filter name")
        .placeholder("Name")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.saved_filter_editor.draft.name)
        })
        .build(kit());
    typing_stop("saved-filter-name", input).grow(1.0).min_w(0.0)
}

fn search_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.saved_filter_editor.draft.search)
        .label("Filter search")
        .placeholder("Name, caption, keywords")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.saved_filter_editor.draft.search)
        })
        .build(kit());
    typing_stop("saved-filter-search", input)
        .grow(1.0)
        .min_w(0.0)
}

fn sent_choice(window: &SettingsWindow) -> El {
    let current = window.saved_filter_editor.draft.sent;
    let selected = SentFilter::ALL
        .iter()
        .position(|&candidate| candidate == current);
    let labels = SentFilter::ALL.map(SentFilter::name);
    let control = SegmentedControl::new(&labels, selected).label("Sent").fit();
    segment_stops(control, "saved-filter-sent", labels.len(), pick_sent)
        .build(theme::segmented_kit())
}

fn pick_sent(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&sent) = SentFilter::ALL.get(picked) {
        state.set_saved_filter_draft_sent(sent);
    }
}

fn camera_choice(photos: &Photos, window: &SettingsWindow, popups: &mut Vec<El>) -> El {
    let open = window.saved_filter_editor.camera_open;
    let current = window
        .saved_filter_editor
        .draft
        .camera
        .as_deref()
        .unwrap_or(ANY_CAMERA);
    let mut names = vec![ANY_CAMERA.to_owned()];
    for model in photos.counts().by_camera.keys() {
        names.push(model.clone());
    }
    if current != ANY_CAMERA && !names.iter().any(|known| known == current) {
        names.push(current.to_owned());
    }
    let option_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    Select::new("saved-filter-camera", &option_refs)
        .appearance(SelectAppearance::Field)
        .width(size::SAVED_FILTER_SELECT)
        .menu_width(size::SAVED_FILTER_SELECT)
        .current(Some(current))
        .label("Camera")
        .open(open)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_saved_filter_camera_menu();
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_saved_filter_camera_menu();
        })
        .on_choose(|state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            let camera = match chosen == ANY_CAMERA {
                true => None,
                false => Some(chosen.to_owned()),
            };
            state.set_saved_filter_draft_camera(camera);
        })
        .build(kit(), popups)
}

fn draft_tag_options(window: &SettingsWindow) -> El {
    let marks = &window.saved_filter_editor.draft.marks;
    let options = [
        (TagOption::Tagged, "Tagged"),
        (TagOption::Untagged, "Untagged"),
    ]
    .map(|(option, name)| {
        let key = format!("saved-filter-{}", name.to_lowercase());
        let content = tag_flag(option == TagOption::Tagged, size::FLAG);
        draft_option_cell(&key, content, marks.is_tag_checked(option), name).on_press(
            move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.change_saved_filter_draft_marks(|marks| marks.toggle_tag(option));
            },
        )
    });
    draft_mark_group(
        "saved-filter-tags",
        "Tag filter",
        &glyphs::TAG,
        marks.tags.enabled,
        options,
        |marks| marks.tags.toggle_group(),
    )
}

fn draft_star_options(window: &SettingsWindow) -> El {
    let group = &window.saved_filter_editor.draft.marks.stars;
    let options = filterable_ratings().map(|rating| {
        let (key, name) = rating_key_and_name(rating);
        draft_option_cell(
            &format!("saved-{key}"),
            rating_option_mark(rating),
            window
                .saved_filter_editor
                .draft
                .marks
                .is_rating_checked(rating),
            &name,
        )
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_saved_filter_draft_marks(|marks| marks.toggle_rating(rating));
        })
    });
    draft_mark_group(
        "saved-filter-stars",
        "Star filter",
        &glyphs::STAR,
        group.enabled,
        options,
        |marks| marks.stars.toggle_group(),
    )
}

fn draft_label_options(window: &SettingsWindow) -> El {
    let marks = &window.saved_filter_editor.draft.marks;
    let options = LabelOption::ALL.into_iter().map(|option| {
        let (key, name) = label_key_and_name(option);
        draft_option_cell(
            &format!("saved-{key}"),
            label_mark(option),
            marks.is_label_checked(option),
            name,
        )
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_saved_filter_draft_marks(|marks| marks.toggle_label(option));
        })
    });
    draft_mark_group(
        "saved-filter-labels",
        "Label filter",
        &glyphs::CIRCLE,
        marks.labels.enabled,
        options,
        |marks| marks.labels.toggle_group(),
    )
}

fn draft_mark_group(
    key: &'static str,
    name: &'static str,
    glyph: &'static Icon,
    enabled: bool,
    options: impl IntoIterator<Item = El>,
    toggle: fn(&mut MarkFilter),
) -> El {
    let ink = match enabled {
        true => colors().text,
        false => colors().line_dim,
    };
    let toggle_icon = ringed(
        el().size(size::FILTER_CELL, size::FILTER_CELL)
            .radius(size::CHIP_RADIUS)
            .center()
            .child(icon(glyph, size::ICON).color(ink))
            .role("switch")
            .checked(enabled)
            .label(name)
            .hover_fill(colors().raised)
            .focusable(true)
            .keyboard_focus_only()
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.change_saved_filter_draft_marks(toggle);
            }),
    )
    .key(key);
    let dimmed_when_off = match enabled {
        true => 1.0,
        false => size::DISABLED,
    };
    row()
        .center_y()
        .gap(space::S)
        .child(toggle_icon)
        .child(row().center_y().opacity(dimmed_when_off).children(options))
}

fn draft_option_cell(key: &str, content: El, checked: bool, name: &str) -> El {
    let shown = match checked {
        true => 1.0,
        false => size::UNCHECKED,
    };
    ringed(
        el().size(size::FILTER_CELL, size::FILTER_CELL)
            .radius(size::CHIP_RADIUS)
            .center()
            .child(content.opacity(shown))
            .role("checkbox")
            .checked(checked)
            .label(name.to_owned())
            .hover_fill(colors().raised)
            .focusable(true)
            .keyboard_focus_only(),
    )
    .key(key.to_owned())
}

fn draft_details(window: &SettingsWindow) -> Option<El> {
    let shown = window.saved_filter_editor.draft.details.summary_parts();
    if shown.is_empty() {
        return None;
    }
    let clear = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Clear more filters")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.clear_saved_filter_draft_details();
        })
        .build(kit())
        .key("saved-filter-details-clear");
    let summary = text(shown.join(" · "))
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::MONO)
        .color(colors().text);
    Some(
        row()
            .key("saved-filter-details")
            .grow(1.0)
            .min_w(0.0)
            .gap(space::M)
            .center_y()
            .child(summary)
            .child(clear),
    )
}

fn editor_buttons() -> El {
    let save = Button::new("Save")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.save_saved_filter_draft();
        })
        .build(kit())
        .key("saved-filter-save");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_saved_filter_draft();
        })
        .build(kit())
        .key("saved-filter-cancel");
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(spacer())
        .child(cancel)
        .child(save)
}
