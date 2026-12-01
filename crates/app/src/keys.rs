//! Key bindings: `cull_core::Keymap` defaults, the user's TOML on top, parsed into Rune chords.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cull_core::{Action, Keymap};
use rune::{Chord, KeyEvent, KeyPlatform, Tx};

/// `<config dir>/culling-experiment/keymap.toml`.
pub fn default_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("culling-experiment/keymap.toml"))
}

pub struct Keys {
    bindings: Vec<(Chord, Action)>,
    /// What was wrong with the user's file, if anything.
    pub warnings: Vec<String>,
}

impl Keys {
    /// The defaults with `user` (TOML) applied. An action the user binds loses its default
    /// chords, so binding `space = "toggle_tag"` moves tagging from `t` rather than adding to it.
    /// A bad file or chord is reported and skipped; the app still starts.
    pub fn new(user: Option<&str>) -> Self {
        let mut warnings = Vec::new();
        let user = match user.map(Keymap::from_toml) {
            Some(Ok(keymap)) => keymap,
            Some(Err(error)) => {
                warnings.push(error.to_string());
                Keymap::default()
            }
            None => Keymap::default(),
        };
        let mut overridden = BTreeSet::new();
        let mut bindings = Vec::new();
        for (text, &action) in &user.bindings {
            if let Some(chord) = parse(text, &mut warnings) {
                if let Some((_, other)) = find_same(&bindings, &chord) {
                    warnings.push(format!(
                        "{text:?} is bound to both {other:?} and {action:?}"
                    ));
                    continue;
                }
                overridden.insert(action);
                bindings.push((chord, action));
            }
        }
        for (text, action) in Keymap::default_bindings().bindings {
            if !overridden.contains(&action)
                && let Some(chord) = parse(&text, &mut warnings)
                && find_same(&bindings, &chord).is_none()
            {
                bindings.push((chord, action));
            }
        }
        Self { bindings, warnings }
    }

    /// Reads the user file at `path`; a missing file just means the defaults.
    pub fn load(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::new(None);
        };
        match std::fs::read_to_string(path) {
            Ok(text) => Self::new(Some(&text)),
            Err(error) => {
                let mut keys = Self::new(None);
                if error.kind() != std::io::ErrorKind::NotFound {
                    keys.warnings.push(format!("{}: {error}", path.display()));
                }
                keys
            }
        }
    }

    /// How to show the chord bound to `action` on this platform, such as "Ctrl+G" or "⌘G".
    pub fn label(&self, action: Action) -> Option<String> {
        self.bindings
            .iter()
            .find(|(_, a)| *a == action)
            .map(|(chord, _)| chord.label())
    }

    /// The action of a key press. `tx` lets a chord follow the keyboard layout.
    pub fn action(&self, event: &KeyEvent, tx: &Tx) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(chord, _)| chord.matches_tx(event, tx))
            .map(|(_, action)| *action)
    }
}

fn parse(text: &str, warnings: &mut Vec<String>) -> Option<Chord> {
    Chord::parse(text)
        .map_err(|error| warnings.push(error.to_string()))
        .ok()
}

fn find_same<'a>(bindings: &'a [(Chord, Action)], chord: &Chord) -> Option<&'a (Chord, Action)> {
    bindings
        .iter()
        .find(|(other, _)| other.same_keys(chord, KeyPlatform::current()))
}

#[cfg(test)]
mod tests {
    use rune::{Key, Mods};

    use super::*;

    fn press(keys: &Keys, key: Key) -> Option<Action> {
        let event = KeyEvent {
            key,
            mods: Mods::default(),
        };
        keys.action(&event, &Tx::default())
    }

    fn typed(keys: &Keys, text: &str) -> Option<Action> {
        press(keys, Key::Text(text.into()))
    }

    #[test]
    fn every_default_chord_parses_and_dispatches() {
        let keys = Keys::new(None);

        assert_eq!(keys.warnings, Vec::<String>::new());
        assert_eq!(
            keys.bindings.len(),
            Keymap::default_bindings().bindings.len()
        );
        assert_eq!(typed(&keys, "t"), Some(Action::ToggleTag));
        assert_eq!(typed(&keys, "3"), Some(Action::Rate3));
        assert_eq!(press(&keys, Key::Right), Some(Action::NextImage));
        assert_eq!(press(&keys, Key::Escape), Some(Action::CloseLoupe));
    }

    #[test]
    fn a_user_binding_moves_the_action_off_its_default_chord() {
        let keys = Keys::new(Some("[bindings]\n\"p\" = \"toggle_tag\"\n"));

        assert_eq!(typed(&keys, "p"), Some(Action::ToggleTag));
        assert_eq!(typed(&keys, "t"), None);
        assert_eq!(typed(&keys, "z"), Some(Action::ZoomToggle));
    }

    #[test]
    fn a_user_binding_takes_a_chord_from_its_default_action() {
        let keys = Keys::new(Some("[bindings]\n\"Z\" = \"rate5\"\n"));

        assert_eq!(typed(&keys, "z"), Some(Action::Rate5));
        assert_eq!(typed(&keys, "5"), None);
    }

    #[test]
    fn bad_input_is_reported_and_the_defaults_stay() {
        let broken = Keys::new(Some("not toml"));
        let bad_chord = Keys::new(Some("[bindings]\n\"hyper+q\" = \"toggle_tag\"\n"));

        assert_eq!(broken.warnings.len(), 1);
        assert_eq!(typed(&broken, "t"), Some(Action::ToggleTag));
        assert_eq!(bad_chord.warnings.len(), 1);
        assert_eq!(typed(&bad_chord, "t"), Some(Action::ToggleTag));
    }
}
