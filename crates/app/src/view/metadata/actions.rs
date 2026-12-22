use std::path::Path;

use photorig_core::Action;
use rune::{Color, El, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use rune_theme_opencode::icons;

use crate::state::{MetadataTools, State};
use crate::template_name::template_name;
use crate::theme::{colors, kit, size, space, type_};

pub(in crate::view) const ACTION_ROWS: &str = "metadata-actions";

fn template_header(template: Option<&Path>) -> El {
    let name = match template {
        Some(path) => (template_name(path), colors().muted),
        None => ("No template".to_owned(), colors().dim),
    };
    let apply = Button::new("Apply")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::ApplyTemplate, transaction);
        })
        .build(kit())
        .key("apply-template");
    row()
        .key("template-header")
        .w_full()
        .gap(space::M)
        .center_y()
        .child(template_name_button(name.0, name.1))
        .child(apply)
}

fn template_name_button(name: String, color: Color) -> El {
    row()
        .key("template-name")
        .grow(1.0)
        .min_w(0.0)
        .h(size::FIELD)
        .px(space::M)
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
        .child(
            text(name)
                .min_w(0.0)
                .truncate()
                .font(type_::SECONDARY)
                .color(color),
        )
        .child(icon(&icons::CHEVRON_DOWN, size::ICON).color(colors().line_dim))
}

pub(super) fn action_bar(metadata_tools: &MetadataTools, template: Option<&Path>) -> El {
    let paste = action_button("Paste", Action::PasteMetadata)
        .disabled(metadata_tools.copied_metadata().is_none());
    let buttons = row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(split_copy_button())
        .child(paste.build(kit()).key("paste-metadata"))
        .child(
            action_button("Previous", Action::PastePreviousMetadata)
                .build(kit())
                .key("previous-metadata"),
        );
    col()
        .key(ACTION_ROWS)
        .w_full()
        .px(space::XL)
        .py(space::L)
        .gap(space::M)
        .child(template_header(template))
        .child(buttons)
}

fn action_button(label: &'static str, action: Action) -> Button {
    Button::new(label).variant(ButtonVariant::Neutral).on_press(
        move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(action, transaction);
        },
    )
}

fn split_copy_button() -> El {
    let copy = el()
        .key("copy-metadata")
        .grow(1.0)
        .h(size::FIELD)
        .center()
        .child(text("Copy").font(type_::SECONDARY).color(colors().text))
        .role("button")
        .label("Copy")
        .hover_fill(colors().hover)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::CopyMetadataDefault, transaction);
        });
    let divider = el()
        .w(size::HAIRLINE)
        .h(size::FIELD - 2.0 * space::S)
        .fill(colors().line_strong);
    let fields = el()
        .key("copy-fields")
        .w(size::FIELD)
        .h(size::FIELD)
        .center()
        .child(icon(&icons::OUTLINE_DOTS, size::ICON).color(colors().muted))
        .role("button")
        .label("Copy fields")
        .hover_fill(colors().hover)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_copy_fields();
        });
    row()
        .grow(1.0)
        .center_y()
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised)
        .clip_rounded(size::FIELD_RADIUS)
        .child(copy)
        .child(divider)
        .child(fields)
}
