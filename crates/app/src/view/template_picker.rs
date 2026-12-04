use rune::{El, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl};

use crate::settings::ApplyMode;
use crate::state::{EditorStep, State, TemplateChoice, TemplatePickerPurpose, TemplateSource};
use crate::template_name::template_name;
use crate::theme::{self, colors, kit, size, space, type_};

const MOST_ROWS_SHOWN: usize = 8;

pub(super) fn template_dialog(state: &State) -> El {
    col()
        .key("template-picker")
        .w(size::TEMPLATE_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row(state))
        .child(choices(state))
        .child(browse_row())
}

fn title_row(state: &State) -> El {
    let selected = match state.settings.apply_mode {
        ApplyMode::Replace => 0,
        ApplyMode::FillEmpty => 1,
    };
    let mode = SegmentedControl::new(&["Replace", "Fill empty"], Some(selected))
        .label("Mode")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            let mode = match picked {
                0 => ApplyMode::Replace,
                _ => ApplyMode::FillEmpty,
            };
            state.set_apply_mode(mode);
        })
        .build(theme::segmented_kit())
        .key("apply-mode");
    let title = match state.template_picker_purpose {
        TemplatePickerPurpose::ChooseActive => "Choose template",
        TemplatePickerPurpose::ApplyOnce => "Apply template",
    };
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(text(title).font(type_::TITLE).color(colors().text))
        .child(spacer())
        .child(mode)
}

fn choices(state: &State) -> El {
    let list = col()
        .key("template-list")
        .w_full()
        .max_h(MOST_ROWS_SHOWN as f32 * size::CARD_ROW)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if state.template_choices.is_empty() {
        let none = text("No templates").font(type_::BODY).color(colors().dim);
        return list.h(size::CARD_ROW * 3.0).center().child(none);
    }
    list.children(
        state
            .template_choices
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
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.pick_template_file(&path);
        })
}

fn edit_button(position: usize, choice: &TemplateChoice) -> El {
    let path = choice.path.clone();
    Button::new("Edit")
        .variant(ButtonVariant::Ghost)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.edit_template(EditorStep::Open(path.clone()), transaction);
        })
        .build(kit())
        .key(format!("template-edit{position}"))
}

fn browse_row() -> El {
    let new = Button::new("New")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.edit_template(EditorStep::New, transaction);
        })
        .build(kit())
        .key("template-new");
    let browse = Button::new("Browse…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.browse_for_template_file(transaction);
        })
        .build(kit())
        .key("template-browse-file");
    row().w_full().gap(space::M).child(new).child(browse)
}
