mod active_template;
mod codes;
mod invariants;
mod metadata_commands;
mod staging;
mod template_editor;
mod template_menu;
mod template_picker;

pub(crate) use metadata_commands::CopiedMetadata;
pub(crate) use template_editor::{EditorStep, OpenedFile, TemplateEditor, UnsavedAnswer};
pub(crate) use template_picker::{TemplateChoice, TemplatePickerPurpose, TemplateSource};

use std::path::PathBuf;

use photorig_meta::MetadataTemplate;

use crate::metadata::CodeTables;
use crate::recent_templates::RecentTemplates;

pub(crate) struct MetadataTools {
    pub(crate) active_template_file: Option<PathBuf>,
    codes: CodeTables,
    copied_metadata: Option<CopiedMetadata>,
    template_choices: Vec<TemplateChoice>,
    pub(crate) recent_templates: RecentTemplates,
    template_picker_purpose: TemplatePickerPurpose,
    unsaved_template_edit: Option<Box<TemplateEditor>>,
    previews_the_template: bool,
    template_menu: Option<(f32, f32)>,
    template: Option<MetadataTemplate>,
}

impl MetadataTools {
    pub(super) fn new() -> Self {
        Self {
            active_template_file: None,
            codes: CodeTables::default(),
            copied_metadata: None,
            template_choices: Vec::new(),
            recent_templates: RecentTemplates::default(),
            template_picker_purpose: TemplatePickerPurpose::default(),
            unsaved_template_edit: None,
            previews_the_template: false,
            template_menu: None,
            template: None,
        }
    }
}
