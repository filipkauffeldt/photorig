use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, SegmentedControl, TextInput};
use rune_theme_opencode::icons;

use super::name_cut::cut_name;
use crate::settings::NameKind;
use crate::state::{Browsing, Photos, RenameWindow, ShiftWindow, State};
use crate::theme::{colors, field_kit, kit, size, space, type_};
use crate::view_text::counted;

pub(super) fn delete_dialog(photos: &Photos, browsing: &Browsing) -> El {
    let subject = counted(browsing.action_targets().len(), photos.counts().noun());
    confirmation_sheet(Confirmation {
        sheet_key: "delete-sheet",
        title: "Delete",
        close_key: "close-delete",
        subject,
        cancel_key: "cancel-delete",
        confirm_label: "Delete",
        confirm_key: "confirm-delete",
        confirm: |state, transaction| state.confirm_delete(transaction),
        cancel_is_default: false,
    })
}

pub(super) struct Confirmation {
    pub(super) sheet_key: &'static str,
    pub(super) title: &'static str,
    pub(super) close_key: &'static str,
    pub(super) subject: String,
    pub(super) cancel_key: &'static str,
    pub(super) confirm_label: &'static str,
    pub(super) confirm_key: &'static str,
    pub(super) confirm: fn(&mut State, &mut Tx),
    pub(super) cancel_is_default: bool,
}

pub(super) fn confirmation_sheet(confirmation: Confirmation) -> El {
    col()
        .key(confirmation.sheet_key)
        .w(size::CONFIRM_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row(confirmation.title, confirmation.close_key))
        .child(
            text(confirmation.subject.clone())
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(confirmation_footer(&confirmation))
}

fn confirmation_footer(confirmation: &Confirmation) -> El {
    let (cancel_variant, confirm_variant) = match confirmation.cancel_is_default {
        true => (ButtonVariant::Contrast, ButtonVariant::Neutral),
        false => (ButtonVariant::Neutral, ButtonVariant::Contrast),
    };
    let cancel = Button::new("Cancel")
        .variant(cancel_variant)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key(confirmation.cancel_key);
    let run_confirmation = confirmation.confirm;
    let confirm = Button::new(confirmation.confirm_label)
        .variant(confirm_variant)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            run_confirmation(state, transaction);
        })
        .build(kit())
        .key(confirmation.confirm_key);
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(spacer())
        .child(cancel)
        .child(confirm)
}

pub(super) fn rename_dialog(state: &State, window: &RenameWindow) -> El {
    let single = state.rename_edits_one_photo();
    let field_label = match single {
        true => "Name",
        false => "Template",
    };
    let input = TextInput::new(&window.template)
        .label(field_label)
        .placeholder("{filenamebase}")
        .width(None)
        .on_edit_opt(|state: &mut State| state.rename_template_mut())
        .on_change(|_: &mut State, _: &mut Tx| {})
        .build(field_kit())
        .key("rename-template");
    col()
        .key("rename-sheet")
        .w(size::RENAME_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row("Rename", "close-rename"))
        .child(input)
        .children((!single).then(|| rename_preview(state)))
        .child(rename_footer())
}

fn rename_preview(state: &State) -> El {
    let rows = state
        .rename_preview()
        .into_iter()
        .map(|(old, new)| {
            row()
                .w_full()
                .gap(space::M)
                .center_y()
                .child(
                    cut_name(
                        text(old).min_w(0.0).max_w(size::RENAME_OLD_NAME),
                        NameKind::File,
                        &state.settings,
                    )
                    .font(type_::MONO)
                    .color(colors().dim),
                )
                .child(
                    row().grow(1.0).min_w(0.0).child(spacer()).child(
                        cut_name(text(new).min_w(0.0), NameKind::File, &state.settings)
                            .font(type_::MONO)
                            .color(colors().text),
                    ),
                )
        })
        .collect::<Vec<_>>();
    let hidden = state.rename_target_count() > rows.len();
    col()
        .key("rename-preview")
        .gap(space::XXS)
        .children(rows)
        .children(hidden.then(|| text("…").font(type_::MONO).color(colors().dim)))
}

fn rename_footer() -> El {
    let confirm = Button::new("Rename")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply_rename();
        })
        .build(kit())
        .key("confirm-rename");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("cancel-rename");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(spacer())
        .child(cancel)
        .child(confirm)
}

pub(super) fn shift_time_dialog(photos: &Photos, browsing: &Browsing, window: &ShiftWindow) -> El {
    let sign = match window.backwards {
        true => 1,
        false => 0,
    };
    let direction = SegmentedControl::new(&["+", "−"], Some(sign))
        .label("Direction")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            state.set_shift_direction(picked == 1);
        })
        .build(crate::theme::segmented_kit());
    let offset_row = row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::SETTINGS_LABEL)
                .child(text("Offset").font(type_::BODY).color(colors().muted)),
        )
        .child(direction)
        .child(unit_input(
            ("shift-hours", "Hours", "h"),
            &window.hours,
            |state: &mut State| state.shift_hours_mut(),
        ))
        .child(unit_input(
            ("shift-minutes", "Minutes", "m"),
            &window.minutes,
            |state: &mut State| state.shift_minutes_mut(),
        ))
        .child(unit_input(
            ("shift-seconds", "Seconds", "s"),
            &window.seconds,
            |state: &mut State| state.shift_seconds_mut(),
        ));
    col()
        .key("shift-sheet")
        .w(size::SHIFT_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(title_row("Shift capture time", "close-shift-time"))
        .child(offset_row)
        .child(shift_preview(photos, browsing, window))
        .child(shift_footer(photos, browsing, window))
}

fn unit_input(
    (key, label, unit): (&'static str, &'static str, &'static str),
    edit: &rune::TextEdit,
    edited: fn(&mut State) -> Option<&mut rune::TextEdit>,
) -> El {
    row()
        .gap(space::S)
        .center_y()
        .child(number_input(key, label, edit, edited))
        .child(text(unit).font(type_::SECONDARY).color(colors().dim))
}

fn number_input(
    key: &'static str,
    label: &'static str,
    edit: &rune::TextEdit,
    edited: fn(&mut State) -> Option<&mut rune::TextEdit>,
) -> El {
    TextInput::new(edit)
        .label(label)
        .width(Some(size::SHIFT_FIELD))
        .on_edit_opt(edited)
        .on_change(|_: &mut State, _: &mut Tx| {})
        .build(field_kit())
        .key(key)
}

fn shift_preview(photos: &Photos, browsing: &Browsing, window: &ShiftWindow) -> El {
    let rows = photos
        .shifted_time_preview(browsing.cursor(), window.offset_seconds())
        .map(|(before, after)| vec![shift_row("Now", before), shift_row("After", after)])
        .unwrap_or_else(|| {
            vec![
                row().w_full().h(size::SETTINGS_ROW).center_y().child(
                    text("No capture time")
                        .font(type_::BODY)
                        .color(colors().dim),
                ),
            ]
        });
    col().key("shift-preview").gap(space::XXS).children(rows)
}

fn shift_row(label: &'static str, time: chrono::NaiveDateTime) -> El {
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::SETTINGS_LABEL)
                .child(text(label).font(type_::BODY).color(colors().muted)),
        )
        .child(
            text(time.format("%Y-%m-%d %H:%M:%S").to_string())
                .font(type_::MONO)
                .color(colors().text),
        )
}

fn shift_footer(photos: &Photos, browsing: &Browsing, window: &ShiftWindow) -> El {
    let can_shift =
        photos.shift_target_count(&browsing.action_targets()) > 0 && window.offset_seconds() != 0;
    let count = counted(
        photos.shift_target_count(&browsing.action_targets()),
        photos.counts().noun(),
    );
    let confirm = Button::new(format!("Shift {count}"))
        .variant(ButtonVariant::Contrast)
        .disabled(!can_shift)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply_shift_capture_time(transaction);
        })
        .build(kit())
        .key("confirm-shift");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("cancel-shift");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(spacer())
        .child(cancel)
        .child(confirm)
}

fn title_row(title: &'static str, close_key: &'static str) -> El {
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key(close_key);
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(text(title).font(type_::TITLE).color(colors().text))
        .child(spacer())
        .child(close)
}
