use std::path::PathBuf;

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
