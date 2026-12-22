use photorig_core::Action;
use rune::{El, col, row, spacer, text};
use rune_kit::Keybind;

use crate::action_names::NAMED_ACTIONS;
use crate::keys::Keys;
use crate::theme::{colors, kit, size, space, type_};

const COLUMNS: usize = 3;

pub(super) fn shortcut_list(keys: &Keys) -> El {
    let bound: Vec<(Action, &str)> = NAMED_ACTIONS
        .iter()
        .copied()
        .filter(|&(action, _)| keys.chords_of(action).next().is_some())
        .collect();
    let per_column = bound.len().div_ceil(COLUMNS).max(1);
    let columns = bound
        .chunks(per_column)
        .map(|actions| shortcut_column(keys, actions));
    col()
        .key("shortcuts")
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(text("Shortcuts").font(type_::TITLE).color(colors().text))
        .child(row().gap(space::XXL).children(columns))
}

fn shortcut_column(keys: &Keys, actions: &[(Action, &str)]) -> El {
    col()
        .w(size::SHORTCUT_COLUMN)
        .children(actions.iter().map(|&(action, name)| {
            let chips = keys
                .chords_of(action)
                .map(|chord| Keybind::new(&[chord.label()]).keep_case().build(kit()));
            row()
                .w_full()
                .h(size::SHORTCUT_ROW)
                .gap(space::S)
                .center_y()
                .child(
                    text(name.to_owned())
                        .font(type_::SECONDARY)
                        .color(colors().muted),
                )
                .child(spacer())
                .children(chips)
        }))
}
