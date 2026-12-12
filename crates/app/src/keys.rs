use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use photorig_core::{Action, Keymap};
use rune::{Chord, Key, KeyEvent, KeyPlatform, Tx};

use crate::keymap_file::{ChordsByAction, keymap_toml_with, read_keymap_entries};

pub(crate) fn belongs_to_a_text_field(event: &KeyEvent, action: Action) -> bool {
    match action {
        Action::SaveAndNextImage | Action::SaveAndPreviousImage => {
            matches!(event.key, Key::Text(_))
        }
        Action::Rate0
        | Action::Rate1
        | Action::Rate2
        | Action::Rate3
        | Action::Rate4
        | Action::Rate5 => !is_alt_chord(event),
        _ => !is_shortcut_chord(event) || is_text_editing_command(event),
    }
}

// A character with Ctrl+Alt arrives as `Key::Text` where it is AltGr, so it stays typing.
fn is_shortcut_chord(event: &KeyEvent) -> bool {
    match &event.key {
        Key::Command(_) | Key::Function(_) => true,
        Key::Tab => event.mods.ctrl,
        Key::Text(text) => text == " " && event.mods.ctrl && !event.mods.alt,
        _ => false,
    }
}

fn is_alt_chord(event: &KeyEvent) -> bool {
    event.mods.alt && !event.mods.ctrl
}

fn is_text_editing_command(event: &KeyEvent) -> bool {
    let mods = event.mods;
    match event.key {
        Key::Command('z') => !mods.alt,
        Key::Command('a' | 'c' | 'v' | 'x' | 'y') => !mods.alt && !mods.shift,
        _ => false,
    }
}

type Bindings = Vec<(Chord, Action)>;
type UserChords = Vec<(Action, Vec<Chord>)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplacedDefault {
    pub(crate) action: Action,
    pub(crate) chord: Chord,
    pub(crate) holder: Action,
}

pub(crate) struct Keys {
    bindings: Bindings,
    pub(crate) problems: Vec<String>,
    pub(crate) displaced_defaults: Vec<DisplacedDefault>,
}

impl Keys {
    pub(crate) fn new(user_toml: Option<&str>) -> Self {
        let entries = user_toml.map(read_keymap_entries).unwrap_or_default();
        let mut problems = entries.problems;
        let user_chords = parse_user_chords(&entries.chords_by_action, &mut problems);
        Self::with_user_chords(&user_chords, problems)
    }

    pub(crate) fn load(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::new(None);
        };
        match std::fs::read_to_string(path) {
            Ok(user_toml) => Self::new(Some(&user_toml)),
            Err(error) if error.kind() == ErrorKind::NotFound => Self::new(None),
            Err(error) => {
                let mut keys = Self::new(None);
                keys.problems.push(format!("{}: {error}", path.display()));
                keys
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn label(&self, action: Action) -> Option<String> {
        self.chords_of(action).next().map(|chord| chord.label())
    }

    pub(crate) fn chords_of(&self, action: Action) -> impl Iterator<Item = Chord> {
        chords_bound_to(&self.bindings, action)
    }

    pub(crate) fn action_with(&self, chord: Chord) -> Option<Action> {
        action_bound_to(&self.bindings, &chord)
    }

    pub(crate) fn rebound(&self, action: Action, chord: Chord) -> Self {
        let mut bindings: Bindings = self
            .bindings
            .iter()
            .filter(|(other, bound)| {
                *bound != action && !other.same_keys(&chord, KeyPlatform::current())
            })
            .copied()
            .collect();
        bindings.push((chord, action));
        Self::with_user_chords(
            &user_chords_that_differ_from_defaults(&bindings),
            Vec::new(),
        )
    }

    pub(crate) fn saved_toml(&self, existing_toml: Option<&str>) -> String {
        let wanted: BTreeMap<Action, Vec<String>> =
            user_chords_that_differ_from_defaults(&self.bindings)
                .into_iter()
                .map(|(action, chords)| (action, chords.iter().map(Chord::to_string).collect()))
                .collect();
        keymap_toml_with(existing_toml, &wanted, spell_the_same_keys)
    }

    pub(crate) fn action(&self, event: &KeyEvent, transaction: &Tx) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(chord, _)| chord.matches_tx(event, transaction))
            .map(|(_, action)| *action)
    }

    fn with_user_chords(user_chords: &UserChords, mut problems: Vec<String>) -> Self {
        let mut bindings = bind_user_chords(user_chords, &mut problems);
        let displaced_defaults =
            add_defaults_for_actions_the_user_left_alone(&mut bindings, user_chords, &mut problems);
        Self {
            bindings,
            problems,
            displaced_defaults,
        }
    }
}

fn chords_bound_to(bindings: &Bindings, action: Action) -> impl Iterator<Item = Chord> {
    bindings
        .iter()
        .filter(move |(_, bound)| *bound == action)
        .map(|(chord, _)| *chord)
}

fn user_chords_that_differ_from_defaults(bindings: &Bindings) -> UserChords {
    let defaults = Keys::new(None).bindings;
    let spelled = |bindings: &Bindings, action| -> BTreeSet<String> {
        chords_bound_to(bindings, action)
            .map(|chord| chord.to_string())
            .collect()
    };
    let every_action: BTreeSet<Action> = bindings
        .iter()
        .chain(&defaults)
        .map(|(_, action)| *action)
        .collect();
    every_action
        .into_iter()
        .filter(|&action| spelled(bindings, action) != spelled(&defaults, action))
        .map(|action| (action, chords_bound_to(bindings, action).collect()))
        .collect()
}

fn spell_the_same_keys(left: &[String], right: &[String]) -> bool {
    let parse_all = |spellings: &[String]| -> Option<Vec<Chord>> {
        spellings
            .iter()
            .map(|spelling| Chord::parse(spelling).ok())
            .collect()
    };
    let (Some(left), Some(right)) = (parse_all(left), parse_all(right)) else {
        return false;
    };
    let covers = |these: &[Chord], those: &[Chord]| {
        these.iter().all(|chord| {
            those
                .iter()
                .any(|other| other.same_keys(chord, KeyPlatform::current()))
        })
    };
    covers(&left, &right) && covers(&right, &left)
}

fn parse_user_chords(chords_by_action: &ChordsByAction, problems: &mut Vec<String>) -> UserChords {
    let mut user_chords = UserChords::new();
    for (action, spellings) in chords_by_action {
        let chords: Result<Vec<Chord>, _> = spellings
            .iter()
            .map(|spelling| Chord::parse(spelling))
            .collect();
        match chords {
            Ok(chords) => user_chords.push((*action, chords)),
            Err(error) => problems.push(format!("{action:?} keeps its default keys: {error}")),
        }
    }
    user_chords
}

fn bind_user_chords(user_chords: &UserChords, problems: &mut Vec<String>) -> Bindings {
    let mut bindings = Bindings::new();
    for (action, chords) in user_chords {
        for &chord in chords {
            match action_bound_to(&bindings, &chord) {
                Some(other) if other == *action => {}
                Some(other) => problems.push(format!(
                    "{:?} is bound to both {other:?} and {action:?}",
                    chord.to_string()
                )),
                None => bindings.push((chord, *action)),
            }
        }
    }
    bindings
}

fn add_defaults_for_actions_the_user_left_alone(
    bindings: &mut Bindings,
    user_chords: &UserChords,
    problems: &mut Vec<String>,
) -> Vec<DisplacedDefault> {
    let user_actions: BTreeSet<Action> = user_chords.iter().map(|(action, _)| *action).collect();
    let mut displaced = Vec::new();
    for (text, action) in Keymap::default_bindings().bindings {
        if user_actions.contains(&action) {
            continue;
        }
        let Some(chord) = parse_chord(&text, problems) else {
            continue;
        };
        match action_bound_to(bindings, &chord) {
            Some(holder) => displaced.push(DisplacedDefault {
                action,
                chord,
                holder,
            }),
            None => bindings.push((chord, action)),
        }
    }
    displaced.retain(|displaced| chords_bound_to(bindings, displaced.action).next().is_none());
    displaced
}

fn parse_chord(text: &str, problems: &mut Vec<String>) -> Option<Chord> {
    Chord::parse(text)
        .map_err(|error| problems.push(error.to_string()))
        .ok()
}

fn action_bound_to(bindings: &Bindings, chord: &Chord) -> Option<Action> {
    bindings
        .iter()
        .find(|(other, _)| other.same_keys(chord, KeyPlatform::current()))
        .map(|(_, action)| *action)
}

#[cfg(test)]
mod tests {
    use rune::Mods;

    use super::*;

    fn press(keys: &Keys, key: Key) -> Option<Action> {
        let event = KeyEvent {
            key,
            mods: Mods::default(),
        };
        keys.action(&event, &Tx::default())
    }

    fn type_text(keys: &Keys, text: &str) -> Option<Action> {
        press(keys, Key::Text(text.into()))
    }

    #[test]
    fn every_default_chord_parses_and_dispatches() {
        let keys = Keys::new(None);

        assert_eq!(keys.problems, Vec::<String>::new());
        assert_eq!(
            keys.bindings.len(),
            Keymap::default_bindings().bindings.len()
        );
        assert_eq!(type_text(&keys, "t"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "3"), Some(Action::Rate3));
        assert_eq!(press(&keys, Key::Right), Some(Action::NextImage));
        assert_eq!(press(&keys, Key::Tab), Some(Action::TogglePanels));
    }

    #[test]
    fn a_user_binding_moves_the_action_off_its_default_chord() {
        let keys = Keys::new(Some("[actions]\ntoggle_tag = [\"p\"]\n"));

        assert_eq!(type_text(&keys, "p"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "t"), None);
        assert_eq!(type_text(&keys, "z"), Some(Action::ZoomToggle));
    }

    #[test]
    fn a_user_binding_takes_a_chord_from_its_default_action() {
        let keys = Keys::new(Some("[actions]\nrate5 = [\"Z\"]\n"));

        assert_eq!(type_text(&keys, "z"), Some(Action::Rate5));
        assert_eq!(type_text(&keys, "5"), None);
    }

    #[test]
    fn an_empty_list_leaves_the_action_without_a_key() {
        let keys = Keys::new(Some("[actions]\ntoggle_tag = []\n"));

        assert_eq!(keys.problems, Vec::<String>::new());
        assert_eq!(type_text(&keys, "t"), None);
        assert_eq!(keys.chords_of(Action::ToggleTag).count(), 0);
    }

    #[test]
    fn the_old_chord_keyed_file_still_loads() {
        let keys = Keys::new(Some("[bindings]\n\"p\" = \"toggle_tag\"\n"));

        assert_eq!(keys.problems, Vec::<String>::new());
        assert_eq!(type_text(&keys, "p"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "t"), None);
    }

    #[test]
    fn an_unknown_action_is_reported_and_the_rest_of_the_file_applies() {
        let keys = Keys::new(Some("[actions]\nteleport = [\"x\"]\nrate5 = [\"z\"]\n"));

        assert_eq!(keys.problems.len(), 1);
        assert_eq!(type_text(&keys, "z"), Some(Action::Rate5));
    }

    #[test]
    fn a_default_whose_chord_the_user_took_is_reported_as_displaced() {
        let keys = Keys::new(Some("[actions]\nrate5 = [\"mod+g\"]\n"));

        assert_eq!(keys.problems, Vec::<String>::new());
        assert_eq!(keys.chords_of(Action::Ingest).count(), 0);
        assert_eq!(
            keys.displaced_defaults,
            [DisplacedDefault {
                action: Action::Ingest,
                chord: Chord::parse("mod+g").unwrap(),
                holder: Action::Rate5,
            }]
        );
    }

    #[test]
    fn an_action_that_keeps_another_default_chord_is_not_displaced() {
        let keys = Keys::new(Some("[actions]\nrate5 = [\"+\"]\n"));

        assert!(keys.chords_of(Action::ZoomIn).next().is_some());
        assert_eq!(keys.displaced_defaults, []);
    }

    #[test]
    fn a_rebinding_takes_the_chord_over_and_saves_both_changed_actions() {
        let defaults = Keys::new(None);
        let chord = Chord::parse("t").unwrap();
        assert_eq!(defaults.action_with(chord), Some(Action::ToggleTag));

        let rebound = defaults.rebound(Action::Rate5, chord);
        let saved = rebound.saved_toml(Some("[actions]\n"));

        assert_eq!(type_text(&rebound, "t"), Some(Action::Rate5));
        assert_eq!(type_text(&rebound, "5"), None);
        assert_eq!(saved, "[actions]\ntoggle_tag = []\nrate5 = [\"t\"]\n");
        let reloaded = Keys::new(Some(&saved));
        assert_eq!(type_text(&reloaded, "t"), Some(Action::Rate5));
        assert_eq!(reloaded.displaced_defaults, []);
        assert_eq!(defaults.saved_toml(Some("[actions]\n")), "[actions]\n");
    }

    #[test]
    fn saving_keeps_comments_spellings_and_actions_this_version_does_not_know() {
        let existing = "# synced\n[actions]\nteleport = [\"x\"]\nrate5 = [\"Q\"]   # mine\n";
        let keys = Keys::new(Some(existing));

        let rebound = keys.rebound(Action::Rate4, Chord::parse("y").unwrap());

        assert_eq!(
            rebound.saved_toml(Some(existing)),
            "# synced\n[actions]\nteleport = [\"x\"]\nrate5 = [\"Q\"]   # mine\nrate4 = [\"y\"]\n"
        );
    }

    #[test]
    fn keeps_the_defaults_and_reports_bad_input() {
        let broken = Keys::new(Some("not toml"));
        let bad_chord = Keys::new(Some("[actions]\ntoggle_tag = [\"nonsense+q\"]\n"));

        assert_eq!(broken.problems.len(), 1);
        assert_eq!(type_text(&broken, "t"), Some(Action::ToggleTag));
        assert_eq!(bad_chord.problems.len(), 1);
        assert_eq!(type_text(&bad_chord, "t"), Some(Action::ToggleTag));
    }

    #[test]
    fn alt_digits_rate_from_inside_a_text_field_and_plain_digits_stay_text() {
        let digit = |mods: rune::Mods| KeyEvent {
            key: Key::Text("3".into()),
            mods,
        };
        let alt = rune::Mods {
            alt: true,
            ..rune::Mods::default()
        };
        let alt_gr = rune::Mods {
            alt: true,
            ctrl: true,
            ..rune::Mods::default()
        };

        assert!(!belongs_to_a_text_field(&digit(alt), Action::Rate3));
        assert!(belongs_to_a_text_field(
            &digit(rune::Mods::default()),
            Action::Rate3
        ));
        assert!(belongs_to_a_text_field(&digit(alt_gr), Action::Rate3));
    }
}
