use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::{
    EditorStep, MetadataTools, State, TemplateChoice, TemplatePickerPurpose, TemplateSource,
};
use crate::template_name::template_name;
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

const MOST_ROWS_SHOWN: usize = 8;

pub(super) fn template_dialog(metadata_tools: &MetadataTools) -> El {
    col()
        .key("template-picker")
        .w(size::TEMPLATE_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row(metadata_tools))
        .child(overlay_scrolled(choices(metadata_tools)))
        .child(browse_row())
}

fn title_row(metadata_tools: &MetadataTools) -> El {
    let title = match metadata_tools.template_picker_purpose() {
        TemplatePickerPurpose::ChooseActive => "Choose template",
        TemplatePickerPurpose::ApplyOnce => "Apply template",
    };
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(text(title).font(type_::TITLE).color(colors().text))
}

fn choices(metadata_tools: &MetadataTools) -> El {
    let list = col()
        .key("template-list")
        .w_full()
        .max_h(MOST_ROWS_SHOWN as f32 * size::CARD_ROW)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if metadata_tools.template_choices().is_empty() {
        let none = text("No templates").font(type_::BODY).color(colors().dim);
        return list.h(size::CARD_ROW * 3.0).center().child(none);
    }
    list.children(
        metadata_tools
            .template_choices()
            .iter()
            .enumerate()
            .map(|(position, choice)| choice_row(position, choice)),
    )
}

fn choice_row(position: usize, choice: &TemplateChoice) -> El {
    row()
        .w_full()
        .gap(space::S)
        .center_y()
        .child(chosen_by_pressing(position, choice))
        .child(edit_button(position, choice))
}

fn chosen_by_pressing(position: usize, choice: &TemplateChoice) -> El {
    let path = choice.path.clone();
    let place = match choice.source {
        TemplateSource::Saved => "Saved",
        TemplateSource::Recent => "Recent",
    };
    row()
        .key(format!("template{position}"))
        .grow(1.0)
        .min_w(0.0)
        .h(size::CARD_ROW)
        .px(space::L)
        .gap(space::L)
        .radius(size::NAV_RADIUS)
        .center_y()
        .child(
            text(template_name(&choice.path))
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(text(place).font(type_::SECONDARY).color(colors().dim))
        .role("button")
        .hover_fill(colors().raised)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.pick_template_file(&path, transaction);
        })
}

fn edit_button(position: usize, choice: &TemplateChoice) -> El {
    let path = choice.path.clone();
    Button::new("Edit")
        .variant(ButtonVariant::Ghost)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.edit_template(EditorStep::Open(path.clone()), transaction);
        })
        .build(kit())
        .key(format!("template-edit{position}"))
}

fn browse_row() -> El {
    let new = Button::new("New")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.edit_template(EditorStep::New, transaction);
        })
        .build(kit())
        .key("template-new");
    let browse = Button::new("Browse…")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.browse_for_template_file(transaction);
        })
        .build(kit())
        .key("template-browse-file");
    row().w_full().gap(space::M).child(new).child(browse)
}
