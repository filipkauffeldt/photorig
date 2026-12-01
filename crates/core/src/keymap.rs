//! Every user command is an [`Action`]; a [`Keymap`] binds key chords to actions.
//!
//! Chords are stored as strings in Rune's `Chord::parse` syntax (e.g. `"mod+shift+t"`, `"t"`,
//! `"right"`), so this crate stays UI-free; the app parses them with Rune.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    // Navigation
    NextImage,
    PrevImage,
    NextRow,
    PrevRow,
    FirstImage,
    LastImage,
    OpenLoupe,
    CloseLoupe,
    ZoomToggle,
    // Culling
    ToggleTag,
    Rate0,
    Rate1,
    Rate2,
    Rate3,
    Rate4,
    Rate5,
    LabelRed,
    LabelYellow,
    LabelGreen,
    LabelBlue,
    LabelPurple,
    LabelClear,
    // Selection
    SelectAll,
    SelectNone,
    SelectTagged,
    // Metadata
    EditMetadata,
    CopyMetadata,
    PasteMetadata,
    ApplyTemplate,
    // Workflow
    Ingest,
    OpenFolder,
    UploadSelection,
    ExportSelection,
    OpenKeymapEditor,
}

#[derive(Debug, thiserror::Error)]
pub enum KeymapError {
    #[error("invalid keymap TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("chord {chord:?} is bound to both {first:?} and {second:?}")]
    Conflict {
        chord: String,
        first: Action,
        second: Action,
    },
}

/// Chord string -> action. One chord maps to at most one action; an action may have several chords.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keymap {
    pub bindings: BTreeMap<String, Action>,
}

impl Keymap {
    pub fn action_for(&self, chord: &str) -> Option<Action> {
        self.bindings.get(chord).copied()
    }

    pub fn chords_for(&self, action: Action) -> impl Iterator<Item = &str> {
        self.bindings
            .iter()
            .filter(move |(_, a)| **a == action)
            .map(|(c, _)| c.as_str())
    }

    /// Binds `chord` to `action`, returning the action it displaced, if any.
    pub fn bind(&mut self, chord: impl Into<String>, action: Action) -> Option<Action> {
        self.bindings.insert(chord.into(), action)
    }

    pub fn unbind(&mut self, chord: &str) -> Option<Action> {
        self.bindings.remove(chord)
    }

    pub fn from_toml(s: &str) -> Result<Self, KeymapError> {
        Ok(toml::from_str(s)?)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("keymap serializes")
    }

    /// Photo Mechanic-like defaults.
    pub fn default_bindings() -> Self {
        use Action::*;
        let mut k = Self::default();
        for (chord, action) in [
            ("right", NextImage),
            ("left", PrevImage),
            ("down", NextRow),
            ("up", PrevRow),
            ("home", FirstImage),
            ("end", LastImage),
            ("enter", OpenLoupe),
            ("escape", CloseLoupe),
            ("z", ZoomToggle),
            ("t", ToggleTag),
            ("0", Rate0),
            ("1", Rate1),
            ("2", Rate2),
            ("3", Rate3),
            ("4", Rate4),
            ("5", Rate5),
            ("6", LabelRed),
            ("7", LabelYellow),
            ("8", LabelGreen),
            ("9", LabelBlue),
            ("mod+a", SelectAll),
            ("mod+d", SelectNone),
            ("mod+i", EditMetadata),
            ("mod+shift+c", CopyMetadata),
            ("mod+shift+v", PasteMetadata),
            ("mod+g", Ingest),
            ("mod+o", OpenFolder),
            ("mod+u", UploadSelection),
            ("mod+e", ExportSelection),
            ("mod+k", OpenKeymapEditor),
        ] {
            k.bind(chord, action);
        }
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let k = Keymap::default_bindings();
        assert_eq!(Keymap::from_toml(&k.to_toml()).unwrap(), k);
    }

    #[test]
    fn rebinding_a_chord_replaces_its_action() {
        let mut k = Keymap::default_bindings();
        assert_eq!(k.bind("t", Action::Rate5), Some(Action::ToggleTag));
        assert_eq!(k.action_for("t"), Some(Action::Rate5));
    }
}
