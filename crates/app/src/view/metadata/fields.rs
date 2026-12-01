use cull_core::Action;
use rune::{El, KeyEvent, Tx, col, edit_access, row, spacer, text};
use rune_kit::{TextArea, TextInput};

use super::super::marks::shortcut_chip;
use super::{Panel, keywords};
use crate::metadata::{Field, Shared, field_label, field_slug, is_multiline};
use crate::state::State;
use crate::theme::{colors, field_kit, size, space, type_};

pub(super) fn labelled_field(panel: &Panel, field: Field) -> El {
    let control = match (field, panel.edits_one_photo()) {
        (Field::Keywords, true) => keywords::keyword_editor(panel),
        (Field::Keywords, false) => keywords::shared_keyword_chips(panel),
        (_, true) => editable_box(panel.state, field),
        (_, false) => read_only_box(panel, field),
    };
    col()
        .w_full()
        .gap(space::XS)
        .child(label_line(panel, field))
        .child(control)
        .children(replaced_code_hint(panel, field))
        .children(unresolved_tokens(panel, field))
}

fn replaced_code_hint(panel: &Panel, field: Field) -> Option<El> {
    let editor = panel.state.inspector.editor(field);
    let replaced = editor
        .just_replaced_code()
        .filter(|_| editor.text.focused && panel.edits_one_photo())?;
    let undo = panel.state.keys.label(Action::Undo).map(|chord| {
        text(format!("{chord} undoes"))
            .font(type_::SMALL)
            .color(colors().dim)
    });
    let line = row()
        .key(format!("replaced-{}", field_slug(field)))
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            text(replaced.code.clone())
                .font(type_::MONO)
                .color(colors().muted),
        )
        .child(
            text(format!("→ {}", replaced.replacement))
                .font(type_::SMALL)
                .color(colors().dim)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .children(undo);
    Some(line)
}

fn label_line(panel: &Panel, field: Field) -> El {
    let shortcut = match field {
        _ if !panel.edits_one_photo() => None,
        Field::Description => shortcut_chip(panel.state, Action::FocusCaption),
        Field::Keywords => shortcut_chip(panel.state, Action::FocusKeywords),
        _ => None,
    };
    let template_mark = panel.template_value_where_different(field).map(|expected| {
        template_mark()
            .key(format!("differs-{}", field_slug(field)))
            .help(format!("Template: {expected}"))
    });
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            text(field_label(field))
                .font(type_::SMALL)
                .color(colors().muted),
        )
        .children(template_mark)
        .child(spacer())
        .children(shortcut)
}

pub(super) fn template_mark() -> El {
    text("≠ template").font(type_::SMALL).color(colors().dim)
}

pub(super) fn input_box(state: &State, field: Field) -> El {
    let focused = state.inspector.editor(field).text.focused;
    let boxed = col()
        .key(format!("field-{}", field_slug(field)))
        .w_full()
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised);
    match focused {
        true => boxed.outline(size::HAIRLINE, 0.0, colors().dim),
        false => boxed,
    }
}

fn editable_box(state: &State, field: Field) -> El {
    let input = match is_multiline(field) {
        true => multi_line_input(state, field),
        false => single_line_input(state, field),
    };
    input_box(state, field).child(input)
}

fn multi_line_input(state: &State, field: Field) -> El {
    let (fewest_lines, most_lines) = match field {
        Field::Description => size::CAPTION_LINES,
        _ => size::INSTRUCTION_LINES,
    };
    TextArea::new(&state.inspector.editor(field).text)
        .plain()
        .width(None)
        .auto_grow(fewest_lines, most_lines)
        .label(field_label(field))
        .reveal_caret_on_focus(true)
        .on_edit(edit_access(move |state: &mut State| {
            &mut state.inspector.editor_mut(field).text
        }))
        .on_key(
            move |state: &mut State, event: &KeyEvent, transaction: &mut Tx| {
                transaction.instant();
                state.field_key(field, event)
            },
        )
        .on_change(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.field_typed(field);
        })
        .on_focus_change(move |state: &mut State, focused, _: &mut Tx| {
            state.field_focus_changed(field, focused);
        })
        .build(field_kit())
}

pub(super) fn single_line_input(state: &State, field: Field) -> El {
    let placeholder = match field {
        Field::Keywords => "Add…",
        _ => "",
    };
    TextInput::new(&state.inspector.editor(field).text)
        .plain()
        .width(None)
        .height(size::FIELD)
        .text_style(type_::SECONDARY)
        .placeholder(placeholder)
        .label(field_label(field))
        .reveal_caret_on_focus(true)
        .on_edit(edit_access(move |state: &mut State| {
            &mut state.inspector.editor_mut(field).text
        }))
        .on_key(
            move |state: &mut State, event: &KeyEvent, transaction: &mut Tx| {
                transaction.instant();
                state.field_key(field, event)
            },
        )
        .on_change(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.field_typed(field);
        })
        .on_focus_change(move |state: &mut State, focused, _: &mut Tx| {
            state.field_focus_changed(field, focused);
        })
        .build(field_kit())
}

fn read_only_box(panel: &Panel, field: Field) -> El {
    let (value, ink) = match panel.shared_text(field) {
        Shared::Same(value) => (value, colors().text),
        Shared::Differs => ("Differs".to_owned(), colors().dim),
    };
    row()
        .key(format!("field-{}", field_slug(field)))
        .w_full()
        .min_h(size::FIELD)
        .px(space::M)
        .py(space::S)
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised)
        .center_y()
        .child(
            text(value)
                .font(type_::SECONDARY)
                .color(ink)
                .w_full()
                .wrap(),
        )
}

fn unresolved_tokens(panel: &Panel, field: Field) -> Option<El> {
    let unresolved = panel.state.inspector.unresolved(field);
    if unresolved.is_empty() || !panel.edits_one_photo() {
        return None;
    }
    let tokens = unresolved
        .iter()
        .map(|token| text(token.clone()).font(type_::MONO).color(colors().muted));
    Some(
        row()
            .key(format!("unresolved-{}", field_slug(field)))
            .w_full()
            .flex_wrap()
            .gap(space::M)
            .children(tokens),
    )
}
