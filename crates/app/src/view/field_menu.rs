use rune::{El, FieldMenuRequest, PopupAnchor, PopupEntry, PopupMenu, PopupMenuRequest, Tx};
use rune_kit::Menu;

use crate::state::{Menus, State};
use crate::theme::kit;

const RUNE_SPELLCHECK_ITEM: &str = "spellcheck";

pub(crate) fn show_field_menu(_: &mut State, request: FieldMenuRequest, transaction: &mut Tx) {
    let at = request.point();
    transaction.popup_menu(
        with_the_toggle_as_a_command(request.into_menu()),
        PopupAnchor::Point(at.x, at.y),
        |_: &mut State, picked, transaction| transaction.resolve_field_menu(picked),
    );
}

// why: rune_kit opens a menu on its ticked item, so Enter would switch checking off at once.
fn with_the_toggle_as_a_command(mut menu: PopupMenu) -> PopupMenu {
    for entry in &mut menu.entries {
        if let PopupEntry::Item(item) = entry
            && item.id() == RUNE_SPELLCHECK_ITEM
        {
            let change = if item.checked { "off" } else { "on" };
            item.title = format!("Turn spellcheck {change}");
            item.checked = false;
        }
    }
    menu
}

pub(crate) fn show_popup_menu(state: &mut State, request: PopupMenuRequest, _: &mut Tx) {
    state.menus.open_field_menu(request);
}

pub(super) fn field_menu_layer(menus: &Menus) -> Vec<El> {
    let Some(request) = menus.field_menu() else {
        return Vec::new();
    };
    let mut layer = Vec::new();
    let trigger = Menu::from_popup_menu(
        "field-menu",
        request,
        |state: &mut State, picked, transaction: &mut Tx| {
            state.menus.close_field_menu();
            transaction.resolve_popup_menu(picked);
        },
    )
    .build(kit(), &mut layer);
    layer.push(trigger);
    layer
}
