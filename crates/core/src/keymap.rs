use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    NextImage,
    PrevImage,
    NextRow,
    PrevRow,
    NextPage,
    PrevPage,
    FirstImage,
    LastImage,
    OpenLoupe,
    CloseLoupe,
    ZoomToggle,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    ZoomActualSize,
    GridView,
    SingleView,
    CompareView,
    TogglePanels,
    ToggleLeftSidebar,
    ToggleMetadataSidebar,
    ToggleFullScreen,
    ShowShortcuts,
    Search,
    ToggleTag,
    Rate0,
    Rate1,
    Rate2,
    Rate3,
    Rate4,
    Rate5,
    ToggleReject,
    LabelRed,
    LabelYellow,
    LabelGreen,
    LabelBlue,
    LabelPurple,
    LabelClear,
    SetTag,
    SetLabelRed,
    SetLabelYellow,
    SetLabelGreen,
    SetLabelBlue,
    SetLabelPurple,
    SelectAll,
    SelectNone,
    SelectTagged,
    ShowTaggedOnly,
    ShowRatedOnly,
    ClearFilters,
    RotateLeft,
    RotateRight,
    Undo,
    Redo,
    EditMetadata,
    FocusCaption,
    FocusKeywords,
    ExpandCodes,
    SaveAndNextImage,
    SaveAndPreviousImage,
    CopyMetadata,
    CopyMetadataDefault,
    PasteMetadata,
    PastePreviousMetadata,
    ApplyTemplate,
    Ingest,
    OpenFolder,
    CloseFolder,
    SwitchFolder,
    SwitchFolderBack,
    RefreshFolder,
    UploadSelection,
    ExportSelection,
    OpenKeymapEditor,
    OpenSettings,
    OpenInEditor,
    OpenUploadDialog,
    UploadToDefaultDestination,
    ToggleAutoAdvance,
    ToggleShowCrop,
    ToggleFocusPoint,
    ToggleFocusPeaking,
    ReverseSortOrder,
    PlayVoiceMemo,
    DeleteSelection,
    RenameSelection,
    RevealSelection,
    CopySelectionToFolder,
    MoveSelectionToFolder,
    ShiftCaptureTime,
    FindReplace,
    ShowCodeReplacements,
    Crop,
    CopyCrop,
    PasteCrop,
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
            .filter(move |(_, bound_action)| **bound_action == action)
            .map(|(chord, _)| chord.as_str())
    }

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

    pub fn default_bindings() -> Self {
        use Action::*;
        let mut keymap = Self::default();
        for (chord, action) in [
            ("right", NextImage),
            ("left", PrevImage),
            ("down", NextRow),
            ("up", PrevRow),
            ("pagedown", NextPage),
            ("pageup", PrevPage),
            ("home", FirstImage),
            ("end", LastImage),
            ("enter", OpenLoupe),
            ("escape", CloseLoupe),
            ("z", ZoomToggle),
            ("f", ToggleFocusPeaking),
            ("mod+=", ZoomIn),
            ("mod++", ZoomIn),
            ("+", ZoomIn),
            ("mod+-", ZoomOut),
            ("-", ZoomOut),
            ("g", GridView),
            ("e", SingleView),
            ("v", CompareView),
            ("tab", TogglePanels),
            ("mod+b", ToggleLeftSidebar),
            ("mod+shift+b", ToggleMetadataSidebar),
            ("f11", ToggleFullScreen),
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
            ("alt+0", Rate0),
            ("alt+1", Rate1),
            ("alt+2", Rate2),
            ("alt+3", Rate3),
            ("alt+4", Rate4),
            ("alt+5", Rate5),
            ("x", ToggleReject),
            ("alt+x", ToggleReject),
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
            ("mod+shift+t", ShowTaggedOnly),
            ("mod+shift+r", ShowRatedOnly),
            ("mod+shift+backspace", ClearFilters),
            ("mod+i", FocusCaption),
            ("mod+k", FocusKeywords),
            ("ctrl+space", ExpandCodes),
            ("ctrl+shift+space", ShowCodeReplacements),
            ("alt+right", SaveAndNextImage),
            ("alt+left", SaveAndPreviousImage),
            ("mod+shift+c", CopyMetadataDefault),
            ("mod+shift+v", PasteMetadata),
            ("mod+t", ApplyTemplate),
            ("mod+h", FindReplace),
            ("mod+alt+v", PastePreviousMetadata),
            ("mod+g", Ingest),
            ("mod+o", OpenFolder),
            ("mod+w", CloseFolder),
            ("ctrl+tab", SwitchFolder),
            ("ctrl+shift+tab", SwitchFolderBack),
            ("mod+alt+u", OpenUploadDialog),
            ("mod+u", UploadToDefaultDestination),
            ("mod+e", OpenInEditor),
            ("mod+shift+e", ExportSelection),
            ("mod+,", OpenSettings),
            ("p", PlayVoiceMemo),
            ("delete", DeleteSelection),
            ("f2", RenameSelection),
            ("f5", RefreshFolder),
            ("c", Crop),
            ("alt+c", Crop),
            ("shift+c", CopyCrop),
            ("shift+v", PasteCrop),
        ] {
            keymap.bind(chord, action);
        }
        keymap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let defaults = Keymap::default_bindings();
        assert_eq!(Keymap::from_toml(&defaults.to_toml()).unwrap(), defaults);
    }

    #[test]
    fn rebinding_a_chord_replaces_its_action() {
        let mut keymap = Keymap::default_bindings();
        assert_eq!(keymap.bind("t", Action::Rate5), Some(Action::ToggleTag));
        assert_eq!(keymap.action_for("t"), Some(Action::Rate5));
    }
}
