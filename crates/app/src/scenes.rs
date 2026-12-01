use cull_core::{Action, ColorLabel, Rating};
use rune::{Key, KeyEvent, Mods, Tx};

use crate::metadata::{Field, FoldedGroup};
use crate::state::State;

type Scene = (&'static str, fn(&mut State));

pub(crate) const SCENES: &[Scene] = &[
    ("marked", show_marked_grid),
    ("single", show_single_view),
    ("tab", show_grid_without_panels),
    ("zoom", show_zoomed_single_view),
    ("caption", show_caption_being_typed),
    ("unresolved", show_unresolved_code),
    ("keywords", show_keyword_being_typed),
    ("groups", show_every_group_open),
    ("selection", show_several_selected),
    ("pasted", show_pasted_toast),
];

fn show_marked_grid(state: &mut State) {
    let labels = [
        ColorLabel::Red,
        ColorLabel::Green,
        ColorLabel::Yellow,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];
    for (index, record) in state.records.iter_mut().enumerate().take(21) {
        record.tagged = index % 5 == 0 || index == 2;
        record.rating = Rating(if index % 2 == 0 {
            (index % 5 + 1) as u8
        } else {
            0
        });
        record.label = (index % 4 == 2).then(|| labels[index / 4 % labels.len()]);
    }
    state.copying = 21..25;
    state.select(2);
}

fn show_single_view(state: &mut State) {
    show_marked_grid(state);
    state.open_single_view();
}

fn show_grid_without_panels(state: &mut State) {
    show_marked_grid(state);
    state.panels_visible = false;
}

fn show_zoomed_single_view(state: &mut State) {
    state.select(2);
    state.open_single_view();
    state.apply(Action::ZoomToggle, &mut Tx::default());
}

fn show_caption_being_typed(state: &mut State) {
    show_single_view(state);
    state.focus_caption();
    make_room_at_the_caret(state);
    type_into(state, Field::Description, "Coach =jd");
    let closing_delimiter = KeyEvent {
        key: Key::Text("=".into()),
        mods: Mods::default(),
    };
    state.field_key(Field::Description, &closing_delimiter);
    type_into(state, Field::Description, "=");
}

fn make_room_at_the_caret(state: &mut State) {
    let caption = &mut state.inspector.editor_mut(Field::Description).text;
    let caret = caption.focus;
    caption.insert(" ");
    caption.set_caret(caret);
}

fn show_unresolved_code(state: &mut State) {
    show_single_view(state);
    state.focus_caption();
    type_into(state, Field::Description, "Away fans =xx= ");
    state.expand_field(Field::Description);
}

fn show_keyword_being_typed(state: &mut State) {
    show_single_view(state);
    state.focus_keywords();
    type_into(state, Field::Keywords, "away end");
}

fn show_every_group_open(state: &mut State) {
    show_single_view(state);
    state.sidebar_layout.open_groups = FoldedGroup::ALL.into_iter().collect();
    state.focus_field(Field::Headline);
}

fn show_several_selected(state: &mut State) {
    show_marked_grid(state);
    type_into(state, Field::Headline, " again");
    state.select_several(vec![2, 3, 4]);
}

fn show_pasted_toast(state: &mut State) {
    show_single_view(state);
    type_into(state, Field::Headline, " and march to the ground");
    state.select(3);
    state.apply(Action::PastePreviousMetadata, &mut Tx::default());
}

fn type_into(state: &mut State, field: Field, text: &str) {
    state.inspector.editor_mut(field).text.insert(text);
    state.field_typed(field);
}
