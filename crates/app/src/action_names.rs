use photorig_core::Action;

pub(crate) const NAMED_ACTIONS: &[(Action, &str)] = &[
    (Action::NextImage, "Next photo"),
    (Action::PrevImage, "Previous photo"),
    (Action::NextRow, "Row down"),
    (Action::PrevRow, "Row up"),
    (Action::NextPage, "Page down"),
    (Action::PrevPage, "Page up"),
    (Action::FirstImage, "First photo"),
    (Action::LastImage, "Last photo"),
    (Action::GridView, "Grid"),
    (Action::SingleView, "Single"),
    (Action::CompareView, "Compare"),
    (Action::OpenLoupe, "Open photo"),
    (Action::CloseLoupe, "Back"),
    (Action::ZoomToggle, "Toggle zoom"),
    (Action::ZoomIn, "Zoom in"),
    (Action::ZoomOut, "Zoom out"),
    (Action::ZoomFit, "Fit"),
    (Action::ZoomActualSize, "Actual size"),
    (Action::TogglePanels, "Both panels"),
    (Action::ToggleLeftSidebar, "Left sidebar"),
    (Action::ToggleMetadataSidebar, "Metadata sidebar"),
    (Action::ToggleFullScreen, "Full screen"),
    (Action::ToggleTag, "Tag"),
    (Action::Rate0, "No rating"),
    (Action::Rate1, "1 star"),
    (Action::Rate2, "2 stars"),
    (Action::Rate3, "3 stars"),
    (Action::Rate4, "4 stars"),
    (Action::Rate5, "5 stars"),
    (Action::ToggleReject, "Reject"),
    (Action::LabelRed, "Red label"),
    (Action::LabelYellow, "Yellow label"),
    (Action::LabelGreen, "Green label"),
    (Action::LabelBlue, "Blue label"),
    (Action::LabelPurple, "Purple label"),
    (Action::LabelClear, "No label"),
    (Action::SetTag, "Set tag"),
    (Action::SetLabelRed, "Set red label"),
    (Action::SetLabelYellow, "Set yellow label"),
    (Action::SetLabelGreen, "Set green label"),
    (Action::SetLabelBlue, "Set blue label"),
    (Action::SetLabelPurple, "Set purple label"),
    (Action::ToggleAutoAdvance, "Auto-advance"),
    (Action::ToggleShowCrop, "Show crop"),
    (Action::ToggleFocusPoint, "Show focus point"),
    (Action::ToggleFocusPeaking, "Show focus peaking"),
    (Action::ReverseSortOrder, "Reverse sort order"),
    (Action::PlayVoiceMemo, "Play voice memo"),
    (Action::SelectAll, "Select all"),
    (Action::SelectNone, "Select none"),
    (Action::SelectTagged, "Select tagged"),
    (Action::ShowTaggedOnly, "Show tagged only"),
    (Action::ShowRatedOnly, "Show rated only"),
    (Action::ClearFilters, "Clear filters"),
    (Action::RotateLeft, "Rotate left"),
    (Action::RotateRight, "Rotate right"),
    (Action::Crop, "Crop"),
    (Action::CopyCrop, "Copy crop"),
    (Action::PasteCrop, "Paste crop"),
    (Action::Undo, "Undo"),
    (Action::Redo, "Redo"),
    (Action::Search, "Search"),
    (Action::OpenFolder, "Open folder"),
    (Action::CloseFolder, "Close folder"),
    (Action::SwitchFolder, "Switch folder"),
    (Action::SwitchFolderBack, "Switch folder, backwards"),
    (Action::RefreshFolder, "Refresh"),
    (Action::Ingest, "Ingest"),
    (Action::OpenInEditor, "Open in editor"),
    (Action::OpenUploadDialog, "Upload dialog"),
    (
        Action::UploadToDefaultDestination,
        "Upload to default destination",
    ),
    (Action::UploadSelection, "Upload selection"),
    (Action::ExportSelection, "Export"),
    (Action::EditMetadata, "Edit metadata"),
    (Action::FocusCaption, "Caption"),
    (Action::FocusKeywords, "Keywords"),
    (Action::ExpandCodes, "Expand codes"),
    (Action::SaveAndNextImage, "Save, next photo"),
    (Action::SaveAndPreviousImage, "Save, previous photo"),
    (Action::CopyMetadata, "Copy metadata fields"),
    (Action::CopyMetadataDefault, "Copy metadata"),
    (Action::PasteMetadata, "Paste metadata"),
    (Action::PastePreviousMetadata, "Same as previous"),
    (Action::ApplyTemplate, "Apply template"),
    (Action::FindReplace, "Find and replace"),
    (Action::ShowCodeReplacements, "Code replacements"),
    (Action::ShowShortcuts, "Shortcuts"),
    (Action::OpenSettings, "Settings"),
    (Action::OpenKeymapEditor, "Keyboard settings"),
    (Action::DeleteSelection, "Delete"),
    (Action::RenameSelection, "Rename"),
    (Action::RevealSelection, "Reveal in file manager"),
    (Action::CopySelectionToFolder, "Copy to folder"),
    (Action::MoveSelectionToFolder, "Move to folder"),
    (Action::ShiftCaptureTime, "Shift capture time"),
];

pub(crate) fn action_name(action: Action) -> &'static str {
    NAMED_ACTIONS
        .iter()
        .find(|(named, _)| *named == action)
        .map_or("", |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use photorig_core::Keymap;

    use super::*;

    #[test]
    fn names_every_action_that_has_a_default_chord() {
        for action in Keymap::default_bindings().bindings.into_values() {
            assert_ne!(action_name(action), "", "{action:?}");
        }
    }
}
