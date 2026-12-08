use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::Path;

use photorig_core::{Action, Keymap};
use rune::{Chord, Key, KeyEvent, KeyPlatform, Tx};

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

pub(crate) struct Keys {
    bindings: Bindings,
    pub(crate) problems: Vec<String>,
}

impl Keys {
    pub(crate) fn new(user_toml: Option<&str>) -> Self {
        let mut problems = Vec::new();
        let user_keymap = parse_user_keymap(user_toml, &mut problems);
        let mut bindings = parse_user_bindings(&user_keymap, &mut problems);
        add_defaults_for_actions_the_user_left_alone(&mut bindings, &mut problems);
        Self { bindings, problems }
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
        Self::new(Some(&keymap_toml_of_changes(&bindings)))
    }

    pub(crate) fn user_toml(&self) -> String {
        keymap_toml_of_changes(&self.bindings)
    }

    pub(crate) fn action(&self, event: &KeyEvent, transaction: &Tx) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(chord, _)| chord.matches_tx(event, transaction))
            .map(|(_, action)| *action)
    }
}

fn chords_bound_to(bindings: &Bindings, action: Action) -> impl Iterator<Item = Chord> {
    bindings
        .iter()
        .filter(move |(_, bound)| *bound == action)
        .map(|(chord, _)| *chord)
}

fn keymap_toml_of_changes(bindings: &Bindings) -> String {
    let defaults = Keys::new(None).bindings;
    let spelled = |bindings: &Bindings, action| -> BTreeSet<String> {
        chords_bound_to(bindings, action)
            .map(|chord| chord.to_string())
            .collect()
    };
    let mut changes = Keymap::default();
    for &(chord, action) in bindings {
        if spelled(bindings, action) != spelled(&defaults, action) {
            changes.bind(chord.to_string(), action);
        }
    }
    changes.to_toml()
}

fn parse_user_keymap(user_toml: Option<&str>, problems: &mut Vec<String>) -> Keymap {
    match user_toml.map(Keymap::from_toml) {
        Some(Ok(keymap)) => keymap,
        Some(Err(error)) => {
            problems.push(error.to_string());
            Keymap::default()
        }
        None => Keymap::default(),
    }
}

fn parse_user_bindings(user_keymap: &Keymap, problems: &mut Vec<String>) -> Bindings {
    let mut bindings = Bindings::new();
    for (text, &action) in &user_keymap.bindings {
        let Some(chord) = parse_chord(text, problems) else {
            continue;
        };
        match action_bound_to(&bindings, &chord) {
            Some(other) => problems.push(format!(
                "{text:?} is bound to both {other:?} and {action:?}"
            )),
            None => bindings.push((chord, action)),
        }
    }
    bindings
}

fn add_defaults_for_actions_the_user_left_alone(
    bindings: &mut Bindings,
    problems: &mut Vec<String>,
) {
    let user_actions: BTreeSet<Action> = bindings.iter().map(|(_, action)| *action).collect();
    for (text, action) in Keymap::default_bindings().bindings {
        if user_actions.contains(&action) {
            continue;
        }
        let Some(chord) = parse_chord(&text, problems) else {
            continue;
        };
        if action_bound_to(bindings, &chord).is_none() {
            bindings.push((chord, action));
        }
    }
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
        let keys = Keys::new(Some("[bindings]\n\"p\" = \"toggle_tag\"\n"));

        assert_eq!(type_text(&keys, "p"), Some(Action::ToggleTag));
        assert_eq!(type_text(&keys, "t"), None);
        assert_eq!(type_text(&keys, "z"), Some(Action::ZoomToggle));
    }

    #[test]
    fn a_user_binding_takes_a_chord_from_its_default_action() {
        let keys = Keys::new(Some("[bindings]\n\"Z\" = \"rate5\"\n"));

        assert_eq!(type_text(&keys, "z"), Some(Action::Rate5));
        assert_eq!(type_text(&keys, "5"), None);
    }

    #[test]
    fn a_rebinding_takes_the_chord_over_and_saves_only_what_changed() {
        let defaults = Keys::new(None);
        let chord = Chord::parse("t").unwrap();
        assert_eq!(defaults.action_with(chord), Some(Action::ToggleTag));

        let rebound = defaults.rebound(Action::Rate5, chord);
        let saved = rebound.user_toml();

        assert_eq!(type_text(&rebound, "t"), Some(Action::Rate5));
        assert_eq!(type_text(&rebound, "5"), None);
        assert_eq!(
            Keymap::from_toml(&saved)
                .unwrap()
                .bindings
                .into_iter()
                .collect::<Vec<_>>(),
            [("t".to_owned(), Action::Rate5)]
        );
        assert_eq!(
            type_text(&Keys::new(Some(&saved)), "t"),
            Some(Action::Rate5)
        );
        assert!(defaults.user_toml().trim().ends_with("[bindings]"));
    }

    #[test]
    fn keeps_the_defaults_and_reports_bad_input() {
        let broken = Keys::new(Some("not toml"));
        let bad_chord = Keys::new(Some("[bindings]\n\"nonsense+q\" = \"toggle_tag\"\n"));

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
