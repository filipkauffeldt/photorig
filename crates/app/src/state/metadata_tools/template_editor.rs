use std::path::{Path, PathBuf};

use photorig_meta::MetadataTemplate;

use super::MetadataTools;
use super::TemplateChoice;
use crate::template_draft::{EditorTab, TemplateDraft};

const UNTITLED: &str = "Untitled";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditorStep {
    Open(PathBuf),
    New,
    Close,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsavedAnswer {
    Save,
    Discard,
    Cancel,
}

#[derive(Clone)]
pub(crate) struct OpenedFile {
    pub(crate) path: PathBuf,
    original_xmp: Option<String>,
}

impl OpenedFile {
    pub(crate) fn new(path: PathBuf, original_xmp: Option<String>) -> Self {
        Self { path, original_xmp }
    }

    pub(crate) fn original_xmp(&self) -> Option<&str> {
        self.original_xmp.as_deref()
    }
}

#[derive(Clone, Default)]
pub(crate) struct TemplateEditor {
    pub(crate) draft: TemplateDraft,
    saved: MetadataTemplate,
    pub(crate) file: Option<OpenedFile>,
    pub(crate) tab: EditorTab,
    pub(crate) asking: Option<EditorStep>,
    pub(crate) open_mode_menu: Option<crate::metadata::Field>,
    pub(crate) source_type_menu_open: bool,
    pub(crate) choices: Vec<TemplateChoice>,
}

impl TemplateEditor {
    pub(crate) fn is_dirty(&self) -> bool {
        self.draft.template() != self.saved
    }

    pub(crate) fn title(&self) -> String {
        match &self.file {
            Some(file) => crate::template_name::template_name(&file.path),
            None => UNTITLED.to_owned(),
        }
    }

    pub(crate) fn edits(&self, path: &Path) -> bool {
        self.file.as_ref().is_some_and(|file| file.path == path)
    }

    pub(crate) fn show_as_read_from(&mut self, template: &MetadataTemplate, path: PathBuf) {
        self.show(template, Some(OpenedFile::new(path, None)));
    }

    pub(crate) fn show(&mut self, template: &MetadataTemplate, file: Option<OpenedFile>) {
        self.draft = TemplateDraft::of(template);
        self.saved = self.draft.template();
        self.file = file;
        self.open_mode_menu = None;
    }

    pub(crate) fn mark_saved(&mut self, path: &Path, template: MetadataTemplate, written: String) {
        self.draft.name = template.name.clone();
        self.saved = template;
        self.file = Some(OpenedFile::new(
            path.to_owned(),
            photorig_meta::is_xmp_path(path).then_some(written),
        ));
    }

    pub(crate) fn discard_changes(&mut self) {
        self.draft = TemplateDraft::of(&self.saved);
    }
}

impl MetadataTools {
    pub(in crate::state) fn set_aside_an_unsaved_template_edit(
        &mut self,
        mut editor: Box<TemplateEditor>,
    ) {
        editor.draft.add_all_typed_items();
        if editor.is_dirty() {
            self.unsaved_template_edit = Some(editor);
        }
    }

    pub(in crate::state) fn take_unsaved_template_edit(&mut self) -> Box<TemplateEditor> {
        self.unsaved_template_edit.take().unwrap_or_default()
    }

    pub(in crate::state) fn unsaved_template_edit(&self) -> Option<&TemplateEditor> {
        self.unsaved_template_edit.as_deref()
    }

    pub(in crate::state) fn unsaved_template_edit_needs_saving(&mut self) -> bool {
        let Some(editor) = self.unsaved_template_edit.as_deref_mut() else {
            return false;
        };
        editor.draft.add_all_typed_items();
        editor.draft.template() != editor.saved
    }

    pub(in crate::state) fn keep_unsaved_template_saved(
        &mut self,
        path: &Path,
        template: MetadataTemplate,
        written: String,
    ) {
        let Some(editor) = self.unsaved_template_edit.as_deref_mut() else {
            return;
        };
        editor.draft.name = template.name.clone();
        editor.saved = template;
        editor.file = Some(OpenedFile::new(
            path.to_owned(),
            photorig_meta::is_xmp_path(path).then_some(written),
        ));
    }

    pub(crate) fn previews_the_template(&self) -> bool {
        self.previews_the_template
    }

    pub(in crate::state) fn toggle_template_preview(&mut self) {
        self.previews_the_template = !self.previews_the_template;
    }
}
