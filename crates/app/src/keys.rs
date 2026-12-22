use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use photorig_core::{Action, Keymap};
use rune::{Chord, Key, KeyEvent, KeyPlatform, Tx};

use crate::action_names::action_name;
use crate::keymap_file::{keymap_toml_with, read_keymap_entries};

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
        | Action::Rate5
        | Action::ToggleReject
        | Action::Crop => !is_alt_chord(event),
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
type UserSpellings = BTreeMap<Action, Vec<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplacedDefault {
    pub(crate) action: Action,
    pub(crate) chord: Chord,
    pub(crate) holder: Action,
}

pub(crate) struct Keys {
    bindings: Bindings,
    user_spellings: UserSpellings,
    defaults: Keymap,
    pub(crate) problems: Vec<String>,
    pub(crate) displaced_defaults: Vec<DisplacedDefault>,
}

impl Keys {
    pub(crate) fn new(user_toml: Option<&str>) -> Self {
        Self::over_defaults(user_toml, Keymap::default_bindings())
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
                keys.problems.push(format!("cannot read file: {error}"));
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
        let holder = self.action_with(chord).filter(|&holder| holder != action);
        let bindings = bindings_with_chord_moved_to(&self.bindings, action, chord);
        let mut user_spellings = self.user_spellings.clone();
        for touched in std::iter::once(action).chain(holder) {
            user_spellings.insert(touched, spellings_bound_to(&bindings, touched));
        }
        Self::from_spellings(user_spellings, self.defaults.clone(), Vec::new())
    }

    pub(crate) fn saved_toml(&self, existing_toml: Option<&str>) -> String {
        keymap_toml_with(existing_toml, &self.user_spellings, spell_the_same_keys)
    }

    pub(crate) fn action(&self, event: &KeyEvent, transaction: &Tx) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(chord, _)| chord.matches_tx(event, transaction))
            .map(|(_, action)| *action)
    }

    fn over_defaults(user_toml: Option<&str>, defaults: Keymap) -> Self {
        let entries = user_toml.map(read_keymap_entries).unwrap_or_default();
        let user_spellings = entries.chords_by_action.into_iter().collect();
        Self::from_spellings(user_spellings, defaults, entries.problems)
    }

    fn from_spellings(
        user_spellings: UserSpellings,
        defaults: Keymap,
        mut problems: Vec<String>,
    ) -> Self {
        let user_chords = parse_user_chords(&user_spellings, &mut problems);
        let mut bindings = bind_user_chords(&user_chords, &mut problems);
        let displaced_defaults = add_defaults_for_actions_the_user_left_alone(
            &mut bindings,
            &user_chords,
            &defaults,
            &mut problems,
        );
        Self {
            bindings,
            user_spellings,
            defaults,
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

fn spellings_bound_to(bindings: &Bindings, action: Action) -> Vec<String> {
    chords_bound_to(bindings, action)
        .map(|chord| chord.to_string())
        .collect()
}

fn bindings_with_chord_moved_to(bindings: &Bindings, action: Action, chord: Chord) -> Bindings {
    let mut moved: Bindings = bindings
        .iter()
        .filter(|(other, bound)| {
            *bound != action && !other.same_keys(&chord, KeyPlatform::current())
        })
        .copied()
        .collect();
    moved.push((chord, action));
    moved
}

fn spell_the_same_keys(left: &[String], right: &[String]) -> bool {
    if left == right {
        return true;
    }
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

fn parse_user_chords(user_spellings: &UserSpellings, problems: &mut Vec<String>) -> UserChords {
    let mut user_chords = UserChords::new();
    for (action, spellings) in user_spellings {
        let chords: Result<Vec<Chord>, _> = spellings
            .iter()
            .map(|spelling| Chord::parse(spelling))
            .collect();
        match chords {
            Ok(chords) => user_chords.push((*action, chords)),
            Err(error) => problems.push(format!(
                "invalid shortcut for {}: {error}",
                action_name(*action)
            )),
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
                    "{} is assigned to both {} and {}",
                    chord.label(),
                    action_name(other),
                    action_name(*action)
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
    defaults: &Keymap,
    problems: &mut Vec<String>,
) -> Vec<DisplacedDefault> {
    let user_actions: BTreeSet<Action> = user_chords.iter().map(|(action, _)| *action).collect();
    let mut displaced = Vec::new();
    for (text, &action) in &defaults.bindings {
        if user_actions.contains(&action) {
            continue;
        }
        let Some(chord) = parse_chord(text, problems) else {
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

    fn defaults_after_an_update(change: impl FnOnce(&mut Keymap)) -> Keymap {
        let mut defaults = Keymap::default_bindings();
        change(&mut defaults);
        defaults
    }

    fn after_update(user_toml: &str, defaults: Keymap) -> Keys {
        Keys::over_defaults(Some(user_toml), defaults)
    }

    #[test]
    fn your_binding_survives_an_update_that_moves_the_actions_default() {
        let update = defaults_after_an_update(|defaults| {
            defaults.unbind("t");
            defaults.bind("y", Action::ToggleTag);
        });

        let keys = after_update("[actions]\ntoggle_tag = [\"p\"]\n", update);

        assert_eq!(type_text(&keys, "p"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "y"), None);
        assert_eq!(type_text(&keys, "t"), None);
    }

    #[test]
    fn an_action_you_left_alone_follows_its_new_default() {
        let update = defaults_after_an_update(|defaults| {
            defaults.unbind("5");
            defaults.bind("6", Action::Rate5);
        });

        let keys = after_update("[actions]\ntoggle_tag = [\"p\"]\n", update);

        assert_eq!(type_text(&keys, "6"), Some(Action::Rate5));
        assert_eq!(type_text(&keys, "5"), None);
    }

    #[test]
    fn a_new_default_on_a_key_you_use_leaves_your_binding_and_reports_the_new_action() {
        let update = defaults_after_an_update(|defaults| {
            defaults.bind("q", Action::ZoomFit);
        });

        let keys = after_update("[actions]\nrate5 = [\"q\"]\n", update);

        assert_eq!(type_text(&keys, "q"), Some(Action::Rate5));
        assert_eq!(keys.problems, Vec::<String>::new());
        assert_eq!(
            keys.displaced_defaults,
            [DisplacedDefault {
                action: Action::ZoomFit,
                chord: Chord::parse("q").unwrap(),
                holder: Action::Rate5,
            }]
        );
    }

    #[test]
    fn an_action_you_unbound_stays_unbound_when_its_default_changes() {
        let update = defaults_after_an_update(|defaults| {
            defaults.unbind("f1");
            defaults.unbind("shift+/");
            defaults.bind("f3", Action::ShowShortcuts);
        });

        let keys = after_update("[actions]\nshow_shortcuts = []\n", update);

        assert_eq!(keys.chords_of(Action::ShowShortcuts).count(), 0);
    }

    #[test]
    fn a_binding_that_matches_a_later_default_stays_yours_through_the_next_change() {
        let file = "[actions]\ntoggle_tag = [\"y\"]\n";
        let default_becomes_y = defaults_after_an_update(|defaults| {
            defaults.unbind("t");
            defaults.bind("y", Action::ToggleTag);
        });
        let default_becomes_x = defaults_after_an_update(|defaults| {
            defaults.unbind("t");
            defaults.bind("x", Action::ToggleTag);
        });

        let saved = after_update(file, default_becomes_y)
            .rebound(Action::Rate4, Chord::parse("q").unwrap())
            .saved_toml(Some(file));
        let keys = after_update(&saved, default_becomes_x);

        assert_eq!(saved, "[actions]\ntoggle_tag = [\"y\"]\nrate4 = [\"q\"]\n");
        assert_eq!(type_text(&keys, "y"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "x"), None);
    }

    #[test]
    fn a_rebinding_leaves_lines_it_did_not_touch_even_broken_ones() {
        let existing = "\
# synced from my dotfiles
[actions]
rate5 = [\"nonsense+q\"]
toggle_tag = [\"x\"]  # tag on the left hand
zoom_fit = [\"x\"]
teleport = [\"k\"]
";
        let keys = Keys::new(Some(existing));

        let saved = keys
            .rebound(Action::Rate4, Chord::parse("y").unwrap())
            .saved_toml(Some(existing));

        assert_eq!(saved, format!("{existing}rate4 = [\"y\"]\n"));
    }

    #[test]
    fn reset_removes_your_actions_but_keeps_comments_and_unknown_ones() {
        let existing = "# mine\n[actions]\ntoggle_tag = [\"p\"]\nteleport = [\"k\"]\n";

        let saved = Keys::new(None).saved_toml(Some(existing));

        assert_eq!(saved, "# mine\n[actions]\nteleport = [\"k\"]\n");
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
