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
    // Views and panels
    GridView,
    SingleView,
    CompareView,
    /// Tab: hide or show the side panels.
    TogglePanels,
    ShowShortcuts,
    Search,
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
    RotateLeft,
    RotateRight,
    Undo,
    Redo,
    // Metadata
    /// Superseded by `FocusCaption`; kept so existing keymap files still parse.
    EditMetadata,
    /// Focus the caption field (one photo) or open batch caption (several).
    FocusCaption,
    /// Focus the keywords field (one photo) or open batch caption on keywords (several).
    FocusKeywords,
    /// Expand every code and `{variable}` in the focused text field now.
    ExpandCodes,
    /// Copy metadata, choosing the fields in a picker.
    CopyMetadata,
    /// Copy the default field set (Settings → Metadata) without asking.
    CopyMetadataDefault,
    PasteMetadata,
    /// Fill the selection with the previous photo's metadata (default field set).
    PastePreviousMetadata,
    ApplyTemplate,
    // Workflow
    Ingest,
    OpenFolder,
    UploadSelection,
    ExportSelection,
    OpenKeymapEditor,
    /// The settings window (General, Ingest, Metadata, Keyboard, Upload, Editor, Cache).
    OpenSettings,
    /// Open the selected photos in the configured external editor.
    OpenInEditor,
    /// The upload dialog for the selection: destination, rename/resize, send.
    OpenUploadDialog,
    /// Tagging, rating or labelling one photo moves to the next.
    ToggleAutoAdvance,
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

    /// Defaults, carried over from the owner's editing-experiment app. `mod` is ⌘ on macOS and
    /// Ctrl elsewhere. Text fields swallow plain keys; `mod` chords still work while typing.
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
            ("g", GridView),
            ("e", SingleView),
            ("v", CompareView),
            ("tab", TogglePanels),
            ("shift+/", ShowShortcuts),
            ("f1", ShowShortcuts),
            ("mod+f", Search),
            ("t", ToggleTag),
            ("0", Rate0),
            ("1", Rate1),
            ("2", Rate2),
            ("3", Rate3),
            ("4", Rate4),
            ("5", Rate5),
            ("mod+1", LabelRed),
            ("mod+2", LabelYellow),
            ("mod+3", LabelGreen),
            ("mod+4", LabelBlue),
            ("mod+5", LabelPurple),
            ("mod+0", LabelClear),
            ("mod+left", RotateLeft),
            ("mod+right", RotateRight),
            ("mod+z", Undo),
            ("mod+shift+z", Redo),
            ("mod+y", Redo),
            ("mod+a", SelectAll),
            ("mod+d", SelectNone),
            ("mod+i", FocusCaption),
            ("mod+k", FocusKeywords),
            ("ctrl+space", ExpandCodes),
            ("mod+shift+c", CopyMetadataDefault),
            ("mod+c", CopyMetadataDefault),
            ("mod+shift+v", PasteMetadata),
            ("mod+v", PasteMetadata),
            ("mod+alt+v", PastePreviousMetadata),
            ("mod+g", Ingest),
            ("mod+o", OpenFolder),
            ("mod+alt+u", OpenUploadDialog),
            ("mod+e", OpenInEditor),
            ("mod+shift+e", ExportSelection),
            ("mod+,", OpenSettings),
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
