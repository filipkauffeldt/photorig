use rune::{El, ScrollSpec, Tx, col, row, spacer, text};

use crate::state::{EditorStep, State, TemplateChoice};
use crate::template_name::template_name;
use crate::theme::{colors, size, space, type_};

pub(super) fn template_list(state: &State) -> El {
    let editor = &state.template_editor;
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
        .map(|(position, choice)| template_entry(state, position, choice));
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
        .child(entries)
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
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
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

fn template_entry(state: &State, position: usize, choice: &TemplateChoice) -> El {
    let selected = state.template_editor.edits(&choice.path);
    let ink = match selected {
        true => colors().text,
        false => colors().muted,
    };
    entry(
        format!("editor-template{position}"),
        selected,
        EditorStep::Open(choice.path.clone()),
    )
    .child(
        text(template_name(&choice.path))
            .min_w(0.0)
            .truncate()
            .font(type_::SECONDARY)
            .color(ink),
    )
    .child(
        text(cull_meta::extension_of(&choice.path))
            .font(type_::MONO)
            .color(colors().dim),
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
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_template(step.clone(), transaction);
        });
    match selected {
        true => entry.fill(colors().hover),
        false => entry,
    }
}
