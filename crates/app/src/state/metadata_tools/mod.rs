mod codes;
mod metadata_commands;
mod template_editor;
mod template_menu;
mod template_picker;

pub(crate) use metadata_commands::CopiedMetadata;
pub(crate) use template_editor::{EditorStep, OpenedFile, TemplateEditor, UnsavedAnswer};
pub(crate) use template_picker::{TemplateChoice, TemplatePickerPurpose, TemplateSource};

use photorig_meta::MetadataTemplate;

use crate::metadata::CodeTables;

pub(crate) struct MetadataTools {
    pub(crate) codes: CodeTables,
    pub(crate) copied_metadata: Option<CopiedMetadata>,
    pub(crate) template_choices: Vec<TemplateChoice>,
    pub(crate) template_picker_purpose: TemplatePickerPurpose,
    pub(crate) unsaved_template_edit: Option<Box<TemplateEditor>>,
    pub(crate) previews_the_template: bool,
    pub(crate) template_menu: Option<(f32, f32)>,
    pub(crate) template: Option<MetadataTemplate>,
}

impl MetadataTools {
    pub(super) fn new() -> Self {
        Self {
            codes: CodeTables::default(),
            copied_metadata: None,
            template_choices: Vec::new(),
            template_picker_purpose: TemplatePickerPurpose::default(),
            unsaved_template_edit: None,
            previews_the_template: false,
            template_menu: None,
            template: None,
        }
    }
}
