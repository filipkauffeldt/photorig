use rune::{El, KeyEvent, Tx, col, edit_access, row, text};
use rune_kit::{TextArea, TextInput};

use super::{Panel, keywords};
use crate::metadata::{Field, Shared, field_label, field_slug, full_field_label, is_multiline};
use crate::state::{Inspector, State};
use crate::theme::{colors, field_kit, size, space, type_};
use crate::view::source_type_choice::source_type_select;

pub(super) fn labelled_field(panel: &Panel, field: Field, popups: &mut Vec<El>) -> El {
    let control = match (field, panel.edits_one_photo()) {
        (Field::Keywords, true) => keywords::keyword_editor(panel),
        (Field::Keywords, false) => keywords::shared_keyword_chips(panel),
        (Field::DigitalSourceType, true) => {
            input_box(panel.inspector, field).child(source_type_choice(panel.inspector, popups))
        }
        (_, true) => editable_box(panel, field),
        (_, false) => read_only_box(panel, field),
    };
    col()
        .w_full()
        .gap(space::XS)
        .child(label_line(field))
        .child(control)
        .children(replaced_code_hint(panel, field))
        .children(unresolved_tokens(panel, field))
}

fn source_type_choice(inspector: &Inspector, popups: &mut Vec<El>) -> El {
    let field = Field::DigitalSourceType;
    source_type_select(
        "source-type",
        field_label(field),
        &inspector.editor(field).text.text,
        inspector.source_type_menu_open,
        popups,
        |state, open| state.inspector.source_type_menu_open = open,
        State::choose_source_type,
    )
}

fn replaced_code_hint(panel: &Panel, field: Field) -> Option<El> {
    let editor = panel.inspector.editor(field);
    let replaced = editor
        .just_replaced_code()
        .filter(|_| editor.text.focused && panel.edits_one_photo())?;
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
        );
    Some(line)
}

fn label_line(field: Field) -> El {
    text(field_label(field))
        .font(type_::SMALL)
        .color(colors().muted)
}

pub(super) fn input_box(inspector: &Inspector, field: Field) -> El {
    let focused = inspector.editor(field).text.focused;
    let boxed = col()
        .key(format!("field-{}", field_slug(field)))
        .w_full()
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised);
    match focused {
        true => boxed.outline(size::HAIRLINE, 0.0, colors().line_dim),
        false => boxed,
    }
}

fn editable_box(panel: &Panel, field: Field) -> El {
    let inspector = panel.inspector;
    let input = match is_multiline(field) {
        true => multi_line_input(inspector, field),
        false => single_line_input(inspector, field),
    };
    let input = panel
        .spelling
        .apply(field, &inspector.editor(field).text.text, input);
    input_box(inspector, field).child(input)
}

fn multi_line_input(inspector: &Inspector, field: Field) -> El {
    let (fewest_lines, most_lines) = match field {
        Field::Description => size::CAPTION_LINES,
        _ => size::INSTRUCTION_LINES,
    };
    TextArea::new(&inspector.editor(field).text)
        .plain()
        .width(None)
        .auto_grow(fewest_lines, most_lines)
        .label(full_field_label(field))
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
            state.field_typed(field, transaction.input_cause());
        })
        .on_focus_change(move |state: &mut State, focused, _: &mut Tx| {
            state.field_focus_changed(field, focused);
        })
        .build(field_kit())
}

pub(super) fn single_line_input(inspector: &Inspector, field: Field) -> El {
    let placeholder = match field {
        Field::Keywords => "Add…",
        _ => "",
    };
    TextInput::new(&inspector.editor(field).text)
        .plain()
        .width(None)
        .height(size::FIELD)
        .text_style(type_::SECONDARY)
        .placeholder(placeholder)
        .label(full_field_label(field))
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
            state.field_typed(field, transaction.input_cause());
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
    let unresolved = panel.inspector.unresolved(field);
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
