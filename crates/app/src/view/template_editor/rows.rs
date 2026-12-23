use photorig_meta::{ExpansionContext, FieldMode};
use rune::{El, KeyEvent, Tx, col, edit_access_opt, row, text};
use rune_kit::{Checkbox, Select, TextArea, TextInput};

use super::editor_row;
use super::tokens::token_underlines;
use crate::metadata::{Field, field_label, field_slug, full_field_label, is_multiline};
use crate::spelling::SpellCheck;
use crate::state::{MetadataTools, State, TemplateEditor};
use crate::template_draft::DraftRow;
use crate::theme::{colors, field_kit, kit, quiet_kit, size, space, type_};
use crate::view::chips::{chip_row, removable_chip};
use crate::view::source_type_choice::source_type_select;

const NOTHING_TO_SHOW: &str = "—";

pub(super) fn field_rows(
    state: &State,
    editor: &TemplateEditor,
    fields: &[Field],
    popups: &mut Vec<El>,
) -> Vec<El> {
    let context = state.preview_context();
    fields
        .iter()
        .map(|&field| field_row(state, editor, field, context.as_ref(), popups))
        .collect()
}

fn field_row(
    state: &State,
    editor: &TemplateEditor,
    field: Field,
    context: Option<&ExpansionContext>,
    popups: &mut Vec<El>,
) -> El {
    let row = editor.draft.row(field);
    let included = Checkbox::new(row.included)
        .label(format!("Include {}", row_label(field)))
        .hide_label()
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_template_field(field);
        })
        .build(kit())
        .pr(size::CHECKBOX_TRAILING_GAP)
        .key(format!("include-{}", field_slug(field)));
    let preview = context.and_then(|context| state.template_preview(field, context));
    let value = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::XXS)
        .child(value_box(state, editor, field, row, popups))
        .children(preview.map(|expanded| preview_line(field, expanded)));
    let mode = mode_select(editor, field, row, popups);
    editor_row(included, row_label(field), !row.included, value, Some(mode))
        .key(format!("template-row-{}", field_slug(field)))
}

fn row_label(field: Field) -> &'static str {
    match field {
        Field::Title => "Title",
        other => full_field_label(other),
    }
}

fn placeholder(field: Field) -> &'static str {
    match field {
        Field::Title => field_label(field),
        _ if field.takes_a_list() => "Add…",
        _ => "",
    }
}

fn value_box(
    state: &State,
    editor: &TemplateEditor,
    field: Field,
    row: &DraftRow,
    popups: &mut Vec<El>,
) -> El {
    let boxed = col()
        .key(format!("value-{}", field_slug(field)))
        .w_full()
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised);
    let boxed = match row.input.focused {
        true => boxed.outline(size::HAIRLINE, 0.0, colors().line_dim),
        false => boxed,
    };
    let boxed = match row.included {
        true => boxed,
        false => boxed.opacity(size::DISABLED),
    };
    if field == Field::DigitalSourceType {
        return boxed.child(source_type_select(
            &format!("value-choice-{}", field_slug(field)),
            row_label(field),
            &row.input.text,
            editor.source_type_menu_open,
            popups,
            |state, open| state.set_template_source_type_menu(open),
            State::choose_template_source_type,
        ));
    }
    let spelling = SpellCheck {
        on: state.settings.general.check_spelling,
        codes: state.metadata_tools.codes().set(),
    };
    let input = match (field.takes_a_list(), is_multiline(field)) {
        (true, _) => list_input(&state.metadata_tools, field, row),
        (false, true) => multi_line_input(&state.metadata_tools, field, row),
        (false, false) => single_line_input(&state.metadata_tools, field, row),
    };
    boxed.child(spelling.apply(field, &row.input.text, input))
}

fn list_input(metadata_tools: &MetadataTools, field: Field, row: &DraftRow) -> El {
    let chips = row.items.iter().enumerate().map(|(position, item)| {
        removable_chip(
            format!("remove-{}-{position}", field_slug(field)),
            item,
            token_underlines(metadata_tools, item),
            move |state, _| state.remove_template_item(field, position),
        )
    });
    let input = col()
        .grow(1.0)
        .min_w(size::KEYWORD_INPUT)
        .child(single_line_input(metadata_tools, field, row));
    let list = chip_row().children(chips).child(input);
    match row.items.is_empty() {
        true => list,
        false => list.pl(space::S),
    }
}

fn single_line_input(metadata_tools: &MetadataTools, field: Field, row: &DraftRow) -> El {
    TextInput::new(&row.input)
        .plain()
        .width(None)
        .height(size::FIELD)
        .text_style(type_::SECONDARY)
        .placeholder(placeholder(field))
        .label(row_label(field))
        .spans(token_underlines(metadata_tools, &row.input.text))
        .reveal_caret_on_focus(true)
        .on_edit_opt(edit_access_opt(move |state: &mut State| {
            state
                .template_draft_mut()
                .map(|draft| &mut draft.row_mut(field).input)
        }))
        .on_key(
            move |state: &mut State, event: &KeyEvent, transaction: &mut Tx| {
                transaction.instant();
                state.template_field_key(field, event)
            },
        )
        .on_change(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.template_field_typed(field);
        })
        .on_focus_change(move |state: &mut State, focused, _: &mut Tx| {
            if !focused {
                state.leave_template_field(field);
            }
        })
        .build(field_kit())
}

fn multi_line_input(metadata_tools: &MetadataTools, field: Field, row: &DraftRow) -> El {
    let (fewest_lines, most_lines) = match field {
        Field::Description => size::CAPTION_LINES,
        _ => size::INSTRUCTION_LINES,
    };
    TextArea::new(&row.input)
        .plain()
        .width(None)
        .auto_grow(fewest_lines, most_lines)
        .label(row_label(field))
        .spans(token_underlines(metadata_tools, &row.input.text))
        .reveal_caret_on_focus(true)
        .on_edit_opt(edit_access_opt(move |state: &mut State| {
            state
                .template_draft_mut()
                .map(|draft| &mut draft.row_mut(field).input)
        }))
        .on_key(
            move |state: &mut State, event: &KeyEvent, transaction: &mut Tx| {
                transaction.instant();
                state.template_field_key(field, event)
            },
        )
        .on_change(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.template_field_typed(field);
        })
        .build(field_kit())
}

fn preview_line(field: Field, expanded: String) -> El {
    let shown = match expanded.trim().is_empty() {
        true => NOTHING_TO_SHOW.to_owned(),
        false => expanded,
    };
    row()
        .key(format!("preview-{}", field_slug(field)))
        .w_full()
        .px(space::M)
        .child(
            text(shown)
                .w_full()
                .wrap()
                .font(type_::SMALL)
                .color(colors().dim),
        )
}

fn mode_label(mode: FieldMode) -> &'static str {
    match mode {
        FieldMode::Replace => "Replace",
        FieldMode::FillEmpty => "Fill empty",
        FieldMode::Append => "Append",
    }
}

fn modes_offered(field: Field, current: FieldMode) -> Vec<FieldMode> {
    FieldMode::ALL
        .into_iter()
        .filter(|&mode| mode != FieldMode::Append || field.supports_append() || mode == current)
        .collect()
}

fn mode_select(editor: &TemplateEditor, field: Field, row: &DraftRow, popups: &mut Vec<El>) -> El {
    let labels: Vec<&str> = modes_offered(field, row.mode)
        .into_iter()
        .map(mode_label)
        .collect();
    let select = Select::new(format!("mode-{}", field_slug(field)), &labels)
        .current(Some(mode_label(row.mode)))
        .label(format!("Mode for {}", row_label(field)))
        .open(editor.open_mode_menu == Some(field))
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_template_mode_menu(field);
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_template_mode_menu();
        })
        .on_choose(move |state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            if let Some(mode) = FieldMode::ALL
                .into_iter()
                .find(|&mode| mode_label(mode) == chosen)
            {
                state.set_template_field_mode(field, mode);
            }
        })
        .build(quiet_kit(), popups);
    match row.included {
        true => select,
        false => select.opacity(size::DISABLED),
    }
}
