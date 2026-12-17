use rune::{El, Key, KeyEvent, Mods, Tx, el};
use rune_kit::{FieldMetrics, SegmentedControl, Switch};

use crate::state::{State, typing_key};
use crate::theme::{colors, kit, size, switch_kit};

pub(crate) fn ringed(control: El) -> El {
    control.focus_ring(size::KEYS_RING, size::KEYS_RING_OFFSET, colors().text)
}

pub(crate) fn typing_stop(key: &str, field: El) -> El {
    let stop = key.to_owned();
    let typing = typing_key(key);
    let start_typing = typing.clone();
    ringed(el())
        .key(key)
        .radius(FieldMetrics::kit(kit()).radius)
        .focusable(true)
        .keyboard_focus_only()
        .on_key_preview(
            move |_: &mut State, event: &KeyEvent, transaction: &mut Tx| {
                let starts = is_plain_enter(event) && transaction.focused() == Some(stop.as_str());
                if starts {
                    transaction.focus(start_typing.clone(), true);
                }
                starts
            },
        )
        .child(field.key(typing))
}

pub(crate) fn switch_stop<Toggle>(key: &str, switch: Switch, toggle: Toggle) -> El
where
    Toggle: Fn(&mut State, &mut Tx) + 'static,
{
    switch
        .key(key)
        .on_toggle_tx(toggle)
        .build(switch_kit())
        .keyboard_focus_only()
}

pub(crate) fn segment_stops<Pick>(
    control: SegmentedControl,
    key: &str,
    segment_count: usize,
    pick: Pick,
) -> SegmentedControl
where
    Pick: Fn(&mut State, usize, &mut Tx) + Clone + 'static,
{
    let manual = control.on_pick(pick).no_focus_follows();
    (0..segment_count).fold(manual, |control, segment| {
        control.segment_key(segment, format!("{key}-segment{segment}"))
    })
}

fn is_plain_enter(event: &KeyEvent) -> bool {
    event.key == Key::Enter && event.mods == Mods::default()
}
