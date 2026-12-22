use photorig_meta::{DIGITAL_SOURCE_TYPES, digital_source_type_name};
use rune::{El, Tx};
use rune_kit::{Select, SelectAppearance};

use crate::state::State;
use crate::theme::{field_select_kit, size, space};

const NO_SOURCE_TYPE: &str = "—";

pub(super) fn source_type_select(
    key: &str,
    label: &str,
    stored: &str,
    open: bool,
    popups: &mut Vec<El>,
    on_toggle: fn(&mut State, bool),
    on_choose: fn(&mut State, &str),
) -> El {
    let current = match stored.is_empty() {
        true => NO_SOURCE_TYPE,
        false => digital_source_type_name(stored),
    };
    let mut names = vec![NO_SOURCE_TYPE];
    names.extend(DIGITAL_SOURCE_TYPES.map(|(_, name)| name));
    if !names.contains(&current) {
        names.push(current);
    }
    let kept = stored.to_owned();
    Select::new(key, &names)
        .current(Some(current))
        .label(label.to_owned())
        .appearance(SelectAppearance::Field)
        .fill()
        .open(open)
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_toggle(state, !open);
        })
        .on_close_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_toggle(state, false);
        })
        .on_choose(move |state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            on_toggle(state, false);
            on_choose(state, &source_type_uri(chosen, &kept));
        })
        .build(field_select_kit(), popups)
        .h(size::FIELD)
        .radius(size::FIELD_RADIUS)
        .pl(space::M)
}

fn source_type_uri(chosen: &str, stored: &str) -> String {
    if chosen == NO_SOURCE_TYPE {
        return String::new();
    }
    DIGITAL_SOURCE_TYPES
        .iter()
        .find(|(_, name)| *name == chosen)
        .map_or_else(|| stored.to_owned(), |&(uri, _)| uri.to_owned())
}
