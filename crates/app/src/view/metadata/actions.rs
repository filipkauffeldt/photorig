use std::path::Path;

use photorig_core::Action;
use rune::{Color, El, Icon, Tx, col, el, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, glyphs as kit_glyphs,
};
use rune_theme_opencode::icons;

use crate::state::{MetadataTools, State};
use crate::template_name::template_name;
use crate::theme::{colors, kit, size, space, type_};
use crate::view::glyphs;

pub(in crate::view) const ACTION_ROWS: &str = "metadata-actions";

pub(super) fn action_bar(metadata_tools: &MetadataTools, template: Option<&Path>) -> El {
    let divider = el().w_full().h(size::HAIRLINE).fill(colors().line);
    let template_actions = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S)
        .center_y()
        .child(template_chooser(template))
        .child(apply_button());
    let actions = row()
        .w_full()
        .px(space::L)
        .py(space::L)
        .gap(space::M)
        .center_y()
        .child(template_actions)
        .child(metadata_buttons(metadata_tools));
    col()
        .key(ACTION_ROWS)
        .w_full()
        .child(divider)
        .child(actions)
}

fn template_chooser(template: Option<&Path>) -> El {
    match template {
        Some(path) => {
            let name = template_name(path);
            let shown = name_text(name.clone(), colors().muted).help_when_truncated(name);
            template_name_button(shown)
        }
        None => template_name_button(name_text("No template".to_owned(), colors().dim)),
    }
}

fn name_text(name: String, color: Color) -> El {
    text(name)
        .min_w(0.0)
        .truncate()
        .font(type_::SECONDARY)
        .color(color)
}

fn apply_button() -> El {
    Button::new("Apply")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ApplyTemplate, transaction);
        })
        .build(kit())
        .key("apply-template")
}

fn template_name_button(name: El) -> El {
    row()
        .key("template-name")
        .shrink()
        .min_w(0.0)
        .h(size::FIELD)
        .px(space::S)
        .gap(space::S)
        .center_y()
        .radius(size::FIELD_RADIUS)
        .role("button")
        .label("Choose template")
        .hover_fill(colors().hover)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_template_chooser();
        })
        .on_secondary_press(|state: &mut State, press, transaction: &mut Tx| {
            transaction.instant();
            state.metadata_tools.open_template_menu(press);
        })
        .child(name)
        .child(icon(&icons::CHEVRON_DOWN, size::ICON).color(colors().line_dim))
}

fn metadata_buttons(metadata_tools: &MetadataTools) -> El {
    let nothing_copied = metadata_tools.copied_metadata().is_none();
    let copy = action_button(&kit_glyphs::COPY, "Copy", Action::CopyMetadataDefault).help("Copy");
    let paste = action_button(&glyphs::PASTE, "Paste", Action::PasteMetadata);
    let previous = action_button(
        &glyphs::SAME_AS_PREVIOUS,
        "Previous",
        Action::PastePreviousMetadata,
    );
    row()
        .child(copy.build(kit()).key("copy-metadata"))
        .child(copy_fields_button())
        .child(
            paste
                .help("Paste")
                .disabled(nothing_copied)
                .build(kit())
                .key("paste-metadata"),
        )
        .child(
            previous
                .help("Same as previous")
                .build(kit())
                .key("previous-metadata"),
        )
}

fn icon_button(glyph: &'static Icon, label: &'static str) -> IconButton {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .label(label)
}

fn action_button(glyph: &'static Icon, label: &'static str, action: Action) -> IconButton {
    icon_button(glyph, label).on_press(move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.apply(action, transaction);
    })
}

fn copy_fields_button() -> El {
    icon_button(&icons::OUTLINE_DOTS, "Copy fields")
        .help("Copy fields")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_copy_fields();
        })
        .build(kit())
        .key("copy-fields")
}
