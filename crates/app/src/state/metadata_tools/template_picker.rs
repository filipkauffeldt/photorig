use std::path::PathBuf;

use super::MetadataTools;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TemplateSource {
    Saved,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TemplateChoice {
    pub(crate) path: PathBuf,
    pub(crate) source: TemplateSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TemplatePickerPurpose {
    #[default]
    ChooseActive,
    ApplyOnce,
}

impl MetadataTools {
    pub(crate) fn template_choices(&self) -> &[TemplateChoice] {
        &self.template_choices
    }

    pub(crate) fn template_picker_purpose(&self) -> TemplatePickerPurpose {
        self.template_picker_purpose
    }

    pub(in crate::state) fn prepare_template_picker(
        &mut self,
        choices: Vec<TemplateChoice>,
        purpose: TemplatePickerPurpose,
    ) {
        self.template_choices = choices;
        self.template_picker_purpose = purpose;
    }
}
