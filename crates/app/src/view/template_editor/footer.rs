use rune::{El, Tx, col, row, rule, spacer};
use rune_kit::{Button, ButtonVariant, Switch};

use crate::state::{State, TemplateEditor};
use crate::theme::{colors, kit, size, space, switch_kit};
use crate::view::greyed_out_without_photos;

pub(super) fn editor_footer(state: &State, editor: &TemplateEditor) -> El {
    let dirty = editor.is_dirty();
    let targets = state.browsing.action_targets().len();
    let from_photo = button("From photo", |state, transaction| {
        state.fill_editor_from_photo(transaction);
    })
    .build(kit())
    .key("editor-from-photo");
    let preview = Switch::new(state.metadata_tools.previews_the_template())
        .label("Preview")
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_template_preview();
        })
        .build(switch_kit())
        .key("editor-preview");
    let revert = button("Revert", |state, transaction| {
        state.revert_template_edits(transaction);
    })
    .disabled(!dirty)
    .build(kit())
    .key("editor-revert");
    let save_as = button("Save as", |state, transaction| {
        state.save_template_as(None, transaction);
    })
    .build(kit())
    .key("editor-save-as");
    let save = button("Save", |state, transaction| {
        state.save_template_edits(None, transaction);
    })
    .disabled(editor.file.is_some() && !dirty)
    .build(kit())
    .key("editor-save");
    let apply = Button::new(format!("Apply to {targets}"))
        .variant(ButtonVariant::Contrast)
        .disabled(targets == 0)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            transaction.blur();
            state.apply_edited_template(transaction);
        })
        .build(kit())
        .key("editor-apply");
    let buttons = row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(greyed_out_without_photos(from_photo, &state.photos))
        .child(greyed_out_without_photos(preview, &state.photos))
        .child(spacer())
        .child(revert)
        .child(save_as)
        .child(save)
        .child(apply);
    col()
        .w_full()
        .gap(space::L)
        .child(rule(size::HAIRLINE, colors().line))
        .child(buttons)
}

fn button(label: &'static str, press: fn(&mut State, &mut Tx)) -> Button {
    Button::new(label).variant(ButtonVariant::Neutral).on_press(
        move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            press(state, transaction);
        },
    )
}
