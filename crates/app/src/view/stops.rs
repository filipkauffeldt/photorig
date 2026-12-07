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
    Toggle: Fn(&mut State, &mut Tx) + Clone + 'static,
{
    let shown = switch
        .on_toggle_tx(toggle.clone())
        .build(switch_kit())
        .focusable(false);
    ringed(el())
        .key(key)
        .radius(size::SWITCH_RADIUS)
        .focusable(true)
        .keyboard_focus_only()
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| toggle(state, transaction))
        .child(shown)
}

pub(crate) fn segment_stops<Pick>(
    control: SegmentedControl,
    key: &str,
    labels: &[&str],
    pick: Pick,
) -> SegmentedControl
where
    Pick: Fn(&mut State, usize, &mut Tx) + Clone + 'static,
{
    let control = control.on_pick(pick.clone());
    labels
        .iter()
        .enumerate()
        .fold(control, |control, (segment, label)| {
            let stop = segment_stop(key, segment, label, pick.clone());
            control.trailing(segment, stop)
        })
}

fn segment_stop<Pick>(key: &str, segment: usize, label: &str, pick: Pick) -> El
where
    Pick: Fn(&mut State, usize, &mut Tx) + 'static,
{
    ringed(el())
        .key(format!("{key}-segment{segment}"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(size::SEGMENTED_RADIUS - size::SEGMENT_INSET)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .keyboard_focus_only()
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            pick(state, segment, transaction);
        })
}

fn is_plain_enter(event: &KeyEvent) -> bool {
    event.key == Key::Enter && event.mods == Mods::default()
}
