use std::path::Path;

use rune::{El, ScrollSpec, Tx, col, row, spacer, text};

use crate::state::{EditorStep, State, TemplateChoice, TemplateEditor};
use crate::template_name::template_name;
use crate::theme::{colors, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn template_list(editor: &TemplateEditor) -> El {
    let new_template = entry(
        "editor-new".to_owned(),
        editor.file.is_none(),
        EditorStep::New,
    )
    .child(
        text("New template")
            .font(type_::SECONDARY)
            .color(colors().muted),
    );
    let templates = editor
        .choices
        .iter()
        .enumerate()
        .map(|(position, choice)| template_entry(editor, position, choice));
    let entries = col()
        .key("editor-templates")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::XXS)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(new_template)
        .children(templates);
    col()
        .w(size::DIALOG_TABS)
        .h_full()
        .px(space::M)
        .py(space::L)
        .gap(space::S)
        .fill(colors().base)
        .child(title_row())
        .child(overlay_scrolled(entries))
}

fn title_row() -> El {
    let add = row()
        .key("editor-add")
        .size(size::FOLDER_CLOSE, size::FOLDER_CLOSE)
        .radius(size::FIELD_RADIUS)
        .center()
        .role("button")
        .label("New template")
        .hover_fill(colors().raised)
        .child(text("+").font(type_::TITLE).color(colors().text))
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_template(EditorStep::New, transaction);
        });
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .px(space::S)
        .center_y()
        .child(text("Templates").font(type_::SMALL).color(colors().dim))
        .child(spacer())
        .child(add)
}

fn template_entry(editor: &TemplateEditor, position: usize, choice: &TemplateChoice) -> El {
    let selected = editor.edits(&choice.path);
    let ink = match selected {
        true => colors().text,
        false => colors().muted,
    };
    let file_type = text(photorig_meta::extension_of(&choice.path))
        .font(type_::MONO)
        .color(colors().dim);
    let trailing = match selected {
        true => file_type,
        false => file_type_or_forget(position, &choice.path, file_type),
    };
    entry(
        format!("editor-template{position}"),
        selected,
        EditorStep::Open(choice.path.clone()),
    )
    .hover_group()
    .child(
        text(template_name(&choice.path))
            .grow(1.0)
            .min_w(0.0)
            .truncate()
            .font(type_::SECONDARY)
            .color(ink),
    )
    .child(trailing)
}

fn file_type_or_forget(position: usize, path: &Path, file_type: El) -> El {
    let path = path.to_owned();
    let forget = row()
        .key(format!("editor-forget{position}"))
        .w_full()
        .h_full()
        .justify_end()
        .center_y()
        .role("button")
        .label("Forget template")
        .hover_group()
        .child(
            text("✕")
                .font(type_::SECONDARY)
                .color(colors().muted)
                .group_color(colors().text),
        )
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.forget_template(&path);
        });
    row()
        .h_full()
        .center_y()
        .child(file_type.group_opacity(1.0, 0.0))
        .child(
            row()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .group_opacity(0.0, 1.0)
                .child(forget),
        )
}

fn entry(key: String, selected: bool, step: EditorStep) -> El {
    let entry = row()
        .key(key)
        .w_full()
        .h(size::CARD_ROW)
        .px(space::M)
        .gap(space::S)
        .radius(size::NAV_RADIUS)
        .center_y()
        .role("button")
        .hover_fill(colors().raised)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_template(step.clone(), transaction);
        });
    match selected {
        true => entry.fill(colors().hover),
        false => entry,
    }
}
