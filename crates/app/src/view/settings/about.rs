use std::rc::Rc;

use photorig_core::Channel;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Link, LinkUnderline, LinkVariant, TextInput};

use super::updates::{build_line, update_controls};
use crate::build_info;
use crate::licence_text::reflowed_for_reading;
use crate::notices::{PHOTORIG_LICENCE, PHOTORIG_LICENCE_NAME, Part, PartGroup, third_party_parts};
use crate::state::{
    LicenceListLine, PHOTORIG, SettingsWindow, ShownLicence, State, licence_list_lines,
};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;
use crate::view::stops::{ringed, typing_stop};

const COPYRIGHT: &str = "Copyright © 2026 Filip Kauffeldt";
const LICENSED_UNDER: &str = "Licensed under GPL-3.0-or-later";
const SOURCE_CODE: &str = "Source code";

pub(super) fn about_settings(state: &State, window: &SettingsWindow, popups: &mut Vec<El>) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::XL)
        .child(identity_and_updates(state, popups))
        .child(licences(window))
}

fn identity_and_updates(state: &State, popups: &mut Vec<El>) -> El {
    row()
        .w_full()
        .gap(space::L)
        .child(identity(state))
        .child(spacer())
        .child(update_controls(state, popups))
}

fn identity(state: &State) -> El {
    col()
        .min_w(0.0)
        .gap(space::XS)
        .children(name_and_build(state))
        .child(text(COPYRIGHT).font(type_::SECONDARY).color(colors().muted))
        .child(
            text(LICENSED_UNDER)
                .font(type_::SECONDARY)
                .color(colors().muted),
        )
        .child(source_code_link())
}

fn name_and_build(state: &State) -> Vec<El> {
    let name = |name: &'static str| text(name).font(type_::TITLE).color(colors().text);
    let build = |line: String| {
        text(line)
            .key("about-version")
            .font(type_::MONO)
            .color(colors().muted)
            .selectable(true)
    };
    match &state.updates.dev {
        Some(dev) => vec![
            name(Channel::Dev.app_name()),
            build(build_line(dev)).truncate(),
        ],
        None => vec![
            row()
                .gap(space::M)
                .center_y()
                .child(name(PHOTORIG))
                .child(build(build_info::version_with_commit())),
        ],
    }
}

fn source_code_link() -> El {
    let link = Link::new(SOURCE_CODE)
        .variant(LinkVariant::Neutral)
        .underline(LinkUnderline::Always)
        .font(type_::SECONDARY)
        .color(colors().text)
        .on_press(|_: &mut State, transaction: &mut Tx| {
            let _ = transaction.open_url(&build_info::source_code_url());
        })
        .build(kit());
    link.key("about-source-code").keyboard_focus_only()
}

fn licences(window: &SettingsWindow) -> El {
    row()
        .key("licences")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(licence_list(window))
        .child(el().w(size::HAIRLINE).h_full().fill(colors().line))
        .child(shown_licence(window.about.shown))
}

fn licence_list(window: &SettingsWindow) -> El {
    let shown = window.about.shown;
    let parts = third_party_parts();
    let filter = window.about.filter.text.clone();
    let lines = Rc::new(licence_list_lines(parts, &filter));
    let keys = Rc::clone(&lines);
    let rows = col()
        .key("licence-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            lines.len(),
            size::LICENCE_ROW,
            move |_: &State, index| line_key(keys[index]).into(),
            move |_: &State, index| licence_list_line(shown, lines[index]),
        )
        .virtual_rows_version(filter);
    col()
        .w(size::LICENCE_LIST)
        .h_full()
        .pr(space::L)
        .gap(space::M)
        .child(filter_field(window, parts.len() + 1))
        .child(overlay_scrolled(
            col()
                .key("licence-list")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows),
        ))
}

fn filter_field(window: &SettingsWindow, part_count: usize) -> El {
    let input = TextInput::new(&window.about.filter)
        .label("Filter parts")
        .placeholder(format!("Filter {part_count} parts"))
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.about.filter)
        })
        .build(kit());
    typing_stop("licence-filter", input)
}

fn line_key(line: LicenceListLine) -> String {
    match line {
        LicenceListLine::PhotoRig => "licence-photorig".to_owned(),
        LicenceListLine::Heading { group, .. } => {
            format!("licence-heading-{}", group_name(group).to_lowercase())
        }
        LicenceListLine::Part(index) => part_key(index),
    }
}

fn part_key(index: usize) -> String {
    third_party_parts()
        .get(index)
        .map_or_else(String::new, |part| {
            format!("licence-{}-{}", part.name, part.version)
        })
}

fn licence_list_line(shown: ShownLicence, line: LicenceListLine) -> El {
    match line {
        LicenceListLine::PhotoRig => part_row(
            "licence-photorig".to_owned(),
            PHOTORIG,
            PHOTORIG_LICENCE_NAME,
            ShownLicence::PhotoRig,
            shown,
        ),
        LicenceListLine::Heading { group, count } => group_heading(group, count),
        LicenceListLine::Part(index) => third_party_row(index, shown),
    }
}

fn third_party_row(index: usize, shown: ShownLicence) -> El {
    match third_party_parts().get(index) {
        Some(part) => part_row(
            part_key(index),
            part.name,
            part.licence,
            ShownLicence::ThirdParty(index),
            shown,
        ),
        None => el(),
    }
}

fn group_heading(group: PartGroup, count: usize) -> El {
    row()
        .w_full()
        .px(space::M)
        .pt(space::L)
        .pb(space::XS)
        .center_y()
        .child(
            text(group_name(group))
                .font(type_::SECONDARY)
                .color(colors().dim),
        )
        .child(spacer())
        .child(
            text(count.to_string())
                .font(type_::MONO)
                .color(colors().dim),
        )
}

fn group_name(group: PartGroup) -> &'static str {
    match group {
        PartGroup::Fonts => "Fonts",
        PartGroup::Libraries => "Libraries",
    }
}

fn part_row(
    key: String,
    name: &'static str,
    licence: &'static str,
    licence_of_row: ShownLicence,
    shown: ShownLicence,
) -> El {
    let selected = licence_of_row == shown;
    let name_color = match selected {
        true => colors().text,
        false => colors().muted,
    };
    let entry = ringed(col())
        .key(key)
        .w_full()
        .px(space::M)
        .py(space::S)
        .gap(space::XXS)
        .radius(size::NAV_RADIUS)
        .child(text(name).font(type_::BODY).color(name_color).truncate())
        .child(
            text(licence)
                .font(type_::MONO)
                .color(colors().dim)
                .truncate(),
        )
        .role("button")
        .label(name)
        .focusable(true)
        .keyboard_focus_only()
        .hover_fill(colors().raised)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.show_licence(licence_of_row);
        });
    match selected {
        true => entry.fill(colors().raised),
        false => entry,
    }
}

fn shown_licence(shown: ShownLicence) -> El {
    let (title, details, licence_text) = describe(shown);
    col()
        .key("shown-licence")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .pl(space::XL)
        .gap(space::XS)
        .child(
            text(title)
                .key("shown-licence-title")
                .font(type_::BODY)
                .color(colors().text)
                .truncate(),
        )
        .child(
            text(details)
                .font(type_::MONO)
                .color(colors().muted)
                .truncate()
                .selectable(true),
        )
        .child(overlay_scrolled(
            col()
                .key("licence-text")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .mt(space::M)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(licence_text)
                        .key("licence-text-body")
                        .w_full()
                        .font(type_::SECONDARY)
                        .color(colors().muted)
                        .wrap()
                        .selectable(true),
                ),
        ))
}

fn describe(shown: ShownLicence) -> (String, String, String) {
    let part = match shown {
        ShownLicence::PhotoRig => None,
        ShownLicence::ThirdParty(index) => third_party_parts().get(index),
    };
    match part {
        Some(part) => describe_part(part),
        None => (
            PHOTORIG.to_owned(),
            PHOTORIG_LICENCE_NAME.to_owned(),
            reflowed_for_reading(PHOTORIG_LICENCE),
        ),
    }
}

fn describe_part(part: &Part<'static>) -> (String, String, String) {
    let title = format!("{} {}", part.name, part.version);
    let details = match part.homepage.is_empty() {
        true => part.licence.to_owned(),
        false => format!("{} · {}", part.licence, part.homepage),
    };
    let licence_text = part
        .licence_texts
        .iter()
        .map(|text| reflowed_for_reading(text))
        .collect::<Vec<_>>()
        .join("\n\n\n");
    (title, details, licence_text)
}
