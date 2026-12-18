use std::path::{Path, PathBuf};

use photorig_core::ColorLabel;
use photorig_meta::{
    ExpansionContext, FieldMode, MetaError, MetadataTemplate, TemplateLabel,
    expand_codes_then_variables, load_template, save_template, template_save_path, token_ranges,
};
use rune::{FileDialogOptions, Key, KeyEvent, Tx};

use super::{DialogPlace, Overlay, State, TemplateChoice, TemplateSource};
use crate::metadata::{Field, expansion_context, is_multiline};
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

#[derive(Clone, Default)]
pub(crate) struct TemplateEditor {
    pub(crate) draft: TemplateDraft,
    saved: MetadataTemplate,
    pub(crate) file: Option<OpenedFile>,
    pub(crate) tab: EditorTab,
    pub(crate) asking: Option<EditorStep>,
    pub(crate) open_mode_menu: Option<Field>,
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
        let file = OpenedFile {
            path,
            original_xmp: None,
        };
        self.show(template, Some(file));
    }

    fn show(&mut self, template: &MetadataTemplate, file: Option<OpenedFile>) {
        self.draft = TemplateDraft::of(template);
        self.saved = self.draft.template();
        self.file = file;
        self.open_mode_menu = None;
    }

    fn discard_changes(&mut self) {
        self.draft = TemplateDraft::of(&self.saved);
    }
}

impl State {
    pub(crate) fn edit_template(&mut self, step: EditorStep, transaction: &mut Tx) {
        if let EditorStep::Open(path) = &step
            && !self
                .edited_template()
                .is_some_and(|editor| editor.edits(path))
            && self.read_template_or_report(path).is_none()
        {
            return;
        }
        self.show_template_editor();
        let resumes_the_draft = self
            .editor_showing_the_file_of(&step)
            .is_some_and(TemplateEditor::is_dirty);
        if !resumes_the_draft {
            self.take_editor_step(step, transaction);
        }
    }

    pub(crate) fn edit_active_template(&mut self, transaction: &mut Tx) {
        let step = match &self.settings.metadata_template {
            Some(active) => EditorStep::Open(active.clone()),
            None => EditorStep::New,
        };
        self.edit_template(step, transaction);
    }

    fn show_template_editor(&mut self) {
        self.commit_open_field();
        self.reload_code_tables();
        self.open_metadata(self.browsing.cursor());
        match self.template_editor().is_some() {
            true => self.close_the_dialogs_above_the_template_editor(),
            false => self.open_the_template_editor_dialog(),
        }
        if let Some(editor) = self.template_editor_mut() {
            editor.tab = EditorTab::default();
            editor.asking = None;
        }
        self.list_templates_in_the_editor();
    }

    fn close_the_dialogs_above_the_template_editor(&mut self) {
        while !matches!(self.overlay, Overlay::TemplateEditor(_) | Overlay::None) {
            self.close_the_top_dialog();
        }
    }

    fn open_the_template_editor_dialog(&mut self) {
        let editor = self
            .metadata_tools
            .unsaved_template_edit
            .take()
            .unwrap_or_default();
        let dialog = Overlay::TemplateEditor(editor);
        match matches!(self.overlay, Overlay::Settings(_)) {
            true => self.open_dialog_over(dialog),
            false => self.overlay = dialog,
        }
    }

    pub(super) fn set_aside_an_unsaved_template_edit(&mut self, mut editor: Box<TemplateEditor>) {
        editor.draft.add_all_typed_items();
        if editor.is_dirty() {
            self.metadata_tools.unsaved_template_edit = Some(editor);
        }
    }

    fn edited_template(&self) -> Option<&TemplateEditor> {
        self.template_editor()
            .or(self.metadata_tools.unsaved_template_edit.as_deref())
    }

    fn edited_template_mut(&mut self) -> Option<&mut TemplateEditor> {
        match self.template_editor().is_some() {
            true => self.template_editor_mut(),
            false => self.metadata_tools.unsaved_template_edit.as_deref_mut(),
        }
    }

    fn list_templates_in_the_editor(&mut self) {
        let mut choices = self.templates_to_choose_from();
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        if let Some(file) = &editor.file
            && !choices.iter().any(|choice| choice.path == file.path)
        {
            choices.push(TemplateChoice {
                path: file.path.clone(),
                source: TemplateSource::Recent,
            });
        }
        editor.choices = choices;
    }

    pub(crate) fn forget_template(&mut self, path: &Path) {
        if self
            .edited_template()
            .is_some_and(|editor| editor.edits(path))
        {
            return;
        }
        self.settings.forget_template(path);
        self.save_settings();
        self.list_templates_in_the_editor();
    }

    pub(crate) fn switch_to_template(&mut self, step: EditorStep, transaction: &mut Tx) {
        if self.editor_showing_the_file_of(&step).is_none() {
            self.take_editor_step(step, transaction);
        }
    }

    fn editor_showing_the_file_of(&self, step: &EditorStep) -> Option<&TemplateEditor> {
        let EditorStep::Open(path) = step else {
            return None;
        };
        self.template_editor().filter(|editor| editor.edits(path))
    }

    pub(crate) fn close_template_editor_asking_about_changes(&mut self, transaction: &mut Tx) {
        self.take_editor_step(EditorStep::Close, transaction);
    }

    fn take_editor_step(&mut self, step: EditorStep, transaction: &mut Tx) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        editor.draft.add_all_typed_items();
        editor.open_mode_menu = None;
        match editor.is_dirty() {
            true => {
                transaction.blur();
                editor.asking = Some(step);
            }
            false => self.perform_editor_step(step, transaction),
        }
    }

    fn perform_editor_step(&mut self, step: EditorStep, transaction: &mut Tx) {
        match step {
            EditorStep::Open(path) => self.load_into_editor(&path),
            EditorStep::New => self.load_a_new_template_into_editor(),
            EditorStep::Close => self.leave_template_editor(),
            EditorStep::Quit => {
                self.leave_template_editor();
                if self.ask_before_closing() == rune::CloseResponse::Close {
                    transaction.close_window();
                }
            }
        }
    }

    fn load_a_new_template_into_editor(&mut self) {
        if let Some(editor) = self.template_editor_mut() {
            editor.show(&MetadataTemplate::default(), None);
        }
    }

    fn load_into_editor(&mut self, path: &Path) {
        if let Some((template, original_xmp)) = self.read_template_or_report(path) {
            let file = OpenedFile {
                path: path.to_owned(),
                original_xmp,
            };
            if let Some(editor) = self.template_editor_mut() {
                editor.show(&template, Some(file));
            }
            self.list_templates_in_the_editor();
        }
    }

    fn read_template_or_report(
        &mut self,
        path: &Path,
    ) -> Option<(MetadataTemplate, Option<String>)> {
        read_template(path)
            .map_err(|error| self.report_problem("Unreadable template", &error))
            .ok()
    }

    fn leave_template_editor(&mut self) {
        self.close_the_top_dialog();
    }

    pub(crate) fn ask_about_unsaved_template_before_closing(&mut self) -> bool {
        let Some(editor) = self.edited_template_mut() else {
            return false;
        };
        editor.draft.add_all_typed_items();
        if !editor.is_dirty() {
            return false;
        }
        if !matches!(self.overlay, Overlay::TemplateEditor(_)) {
            self.show_template_editor();
        }
        if let Some(editor) = self.template_editor_mut() {
            editor.asking = Some(EditorStep::Quit);
        }
        true
    }

    pub(crate) fn answer_unsaved_prompt(&mut self, answer: UnsavedAnswer, transaction: &mut Tx) {
        let asked = self
            .template_editor_mut()
            .and_then(|editor| editor.asking.take());
        let Some(step) = asked else {
            return;
        };
        match answer {
            UnsavedAnswer::Save => self.save_template_edits(Some(step), transaction),
            UnsavedAnswer::Discard => {
                self.discard_template_edits();
                self.perform_editor_step(step, transaction);
            }
            UnsavedAnswer::Cancel => {}
        }
    }

    fn discard_template_edits(&mut self) {
        if let Some(editor) = self.template_editor_mut() {
            editor.discard_changes();
        }
    }

    pub(crate) fn save_template_edits(&mut self, then: Option<EditorStep>, transaction: &mut Tx) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        editor.draft.add_all_typed_items();
        let edited = editor.clone();
        match &edited.file {
            Some(file) => self.write_edited_template(&file.path, &edited, then, transaction),
            None => self.save_template_as(then, transaction),
        }
    }

    pub(crate) fn save_template_as(&mut self, then: Option<EditorStep>, transaction: &mut Tx) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        editor.draft.add_all_typed_items();
        let edited_when_asked = editor.clone();
        let options = self.save_dialog_options(&edited_when_asked);
        transaction.save_file(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(chosen)) => {
                    state.remember_dialog_place(DialogPlace::SetupFiles, &chosen);
                    state.write_to_chosen_path(&chosen, edited_when_asked, then, transaction);
                }
                Ok(None) => {}
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        });
    }

    fn save_dialog_options(&self, editor: &TemplateEditor) -> FileDialogOptions {
        let opened = editor.file.as_ref();
        let directory = opened
            .and_then(|file| file.path.parent().map(Path::to_owned))
            .or_else(|| self.remembered_dialog_folder(DialogPlace::SetupFiles))
            .or_else(|| self.config.templates.clone());
        let stem = opened
            .and_then(|file| file.path.file_stem())
            .map_or_else(|| UNTITLED.into(), |stem| stem.to_string_lossy());
        FileDialogOptions {
            title: "Save template".into(),
            directory,
            file_name: Some(format!("{stem}.xmp")),
            ..FileDialogOptions::default()
        }
        .filter("Photo Mechanic", &["xmp"])
        .filter("TOML", &["toml"])
    }

    fn write_to_chosen_path(
        &mut self,
        chosen: &Path,
        edited_when_asked: TemplateEditor,
        then: Option<EditorStep>,
        transaction: &mut Tx,
    ) {
        let path = template_save_path(chosen);
        if path != chosen && path.exists() {
            let taken = MetaError::TemplateUnwritable {
                path: path.display().to_string(),
                message: "the file already exists".to_owned(),
            };
            self.report_problem("Template not saved", &taken);
            return;
        }
        let edited = self.edited_template().cloned().unwrap_or(edited_when_asked);
        self.write_edited_template(&path, &edited, then, transaction);
    }

    fn write_edited_template(
        &mut self,
        path: &Path,
        editor: &TemplateEditor,
        then: Option<EditorStep>,
        transaction: &mut Tx,
    ) {
        let mut template = editor.draft.template();
        if !editor.edits(path) && editor.file.is_some() {
            template.name = None;
        }
        let original_xmp = editor
            .file
            .as_ref()
            .and_then(|file| file.original_xmp.as_deref());
        let written = match save_template(path, &template, original_xmp) {
            Ok(written) => written,
            Err(error) => {
                self.report_problem("Template not saved", &error);
                return;
            }
        };
        self.keep_as_saved(path, template, written);
        self.use_the_saved_template(path);
        if let Some(step) = then {
            self.perform_editor_step(step, transaction);
        }
    }

    fn keep_as_saved(&mut self, path: &Path, template: MetadataTemplate, written: String) {
        let Some(editor) = self.edited_template_mut() else {
            return;
        };
        editor.draft.name = template.name.clone();
        editor.saved = template;
        editor.file = Some(OpenedFile {
            path: path.to_owned(),
            original_xmp: photorig_meta::is_xmp_path(path).then_some(written),
        });
    }

    fn use_the_saved_template(&mut self, path: &Path) {
        self.settings.remember_template(path.to_owned());
        self.save_settings();
        if self.settings.metadata_template.as_deref() == Some(path) {
            self.apply_metadata_settings();
        }
        self.list_templates_in_the_editor();
    }

    pub(crate) fn revert_template_edits(&mut self, transaction: &mut Tx) {
        transaction.blur();
        self.discard_template_edits();
    }

    pub(crate) fn fill_editor_from_photo(&mut self, transaction: &mut Tx) {
        transaction.blur();
        let Some(photo) = self.open_metadata(self.browsing.cursor()) else {
            return;
        };
        let (Some(fields), Some(marks)) = (self.metadata.fields(photo), self.metadata.marks(photo))
        else {
            return;
        };
        let fields = fields.clone();
        if let Some(editor) = self.template_editor_mut() {
            editor.draft.fill_from(&fields, marks);
        }
    }

    pub(crate) fn apply_edited_template(&mut self) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        editor.draft.add_all_typed_items();
        let template = editor.draft.template();
        self.reload_code_tables();
        self.close_overlay();
        self.apply_to_the_selection(&template);
    }

    pub(crate) fn show_editor_tab(&mut self, tab: EditorTab) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        editor.draft.add_all_typed_items();
        editor.tab = tab;
        editor.open_mode_menu = None;
    }

    pub(crate) fn toggle_template_preview(&mut self) {
        self.reload_code_tables();
        self.open_metadata(self.browsing.cursor());
        self.metadata_tools.previews_the_template = !self.metadata_tools.previews_the_template;
    }

    pub(crate) fn preview_context(&self) -> Option<ExpansionContext> {
        if !self.metadata_tools.previews_the_template {
            return None;
        }
        let record = self.photos.record(self.browsing.cursor())?;
        Some(expansion_context(record, self.current_fields()?))
    }

    pub(crate) fn template_preview(
        &self,
        field: Field,
        context: &ExpansionContext,
    ) -> Option<String> {
        let row = self.template_editor()?.draft.row(field);
        let values = row.values(field);
        let delimiter = self.metadata_tools.codes.set().delimiter();
        let has_tokens = values
            .iter()
            .any(|value| !token_ranges(value, delimiter).is_empty());
        (row.included && has_tokens).then(|| {
            values
                .iter()
                .map(|value| {
                    expand_codes_then_variables(
                        value,
                        context,
                        Some(self.metadata_tools.codes.set()),
                    )
                    .text
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
    }

    pub(crate) fn template_draft_mut(&mut self) -> Option<&mut TemplateDraft> {
        self.template_editor_mut().map(|editor| &mut editor.draft)
    }

    pub(crate) fn toggle_template_field(&mut self, field: Field) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        let row = draft.row_mut(field);
        row.included = !row.included;
    }

    pub(crate) fn toggle_template_mode_menu(&mut self, field: Field) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        let menu = &mut editor.open_mode_menu;
        *menu = (*menu != Some(field)).then_some(field);
    }

    pub(crate) fn close_template_mode_menu(&mut self) {
        if let Some(editor) = self.template_editor_mut() {
            editor.open_mode_menu = None;
        }
    }

    pub(crate) fn set_template_field_mode(&mut self, field: Field, mode: FieldMode) {
        let Some(editor) = self.template_editor_mut() else {
            return;
        };
        let row = editor.draft.row_mut(field);
        row.mode = mode;
        row.included = true;
        editor.open_mode_menu = None;
    }

    pub(crate) fn template_field_typed(&mut self, field: Field) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        let row = draft.row_mut(field);
        row.included = true;
        if field.takes_a_list() && row.input.text.contains(',') {
            row.add_typed_items();
        }
    }

    pub(crate) fn template_field_key(&mut self, field: Field, event: &KeyEvent) -> bool {
        let mods = event.mods;
        let unmodified = !(mods.shift || mods.cmd || mods.alt || mods.ctrl);
        let Some(draft) = self.template_draft_mut() else {
            return false;
        };
        let row = draft.row_mut(field);
        match event.key {
            Key::Enter if unmodified && field.takes_a_list() => {
                row.add_typed_items();
                true
            }
            Key::Enter if unmodified && is_multiline(field) => {
                row.input.insert("\n");
                row.included = true;
                true
            }
            Key::Backspace if field.takes_a_list() && row.input.text.is_empty() => {
                row.remove_item(row.items.len().saturating_sub(1));
                true
            }
            _ => false,
        }
    }

    pub(crate) fn leave_template_field(&mut self, field: Field) {
        if field.takes_a_list()
            && let Some(draft) = self.template_draft_mut()
        {
            draft.row_mut(field).add_typed_items();
        }
    }

    pub(crate) fn remove_template_item(&mut self, field: Field, position: usize) {
        if let Some(draft) = self.template_draft_mut() {
            draft.row_mut(field).remove_item(position);
        }
    }

    pub(crate) fn toggle_template_rating(&mut self) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        draft.rating = match draft.rating {
            Some(_) => None,
            None => Some(0),
        };
    }

    pub(crate) fn set_template_rating(&mut self, rating: u8) {
        if let Some(draft) = self.template_draft_mut() {
            draft.rating = Some(rating);
        }
    }

    pub(crate) fn choose_template_label(&mut self, label: ColorLabel) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        draft.label = match draft.label == Some(TemplateLabel::Color(label)) {
            true => Some(TemplateLabel::Cleared),
            false => Some(TemplateLabel::Color(label)),
        };
    }

    pub(crate) fn clear_template_label(&mut self) {
        if let Some(draft) = self.template_draft_mut() {
            draft.label = Some(TemplateLabel::Cleared);
        }
    }

    pub(crate) fn set_template_tag(&mut self, tagged: bool) {
        if let Some(draft) = self.template_draft_mut() {
            draft.tagged = Some(tagged);
        }
    }

    pub(crate) fn toggle_template_label(&mut self) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        draft.label = match draft.label {
            Some(_) => None,
            None => Some(TemplateLabel::Cleared),
        };
    }

    pub(crate) fn toggle_template_tag(&mut self) {
        let Some(draft) = self.template_draft_mut() else {
            return;
        };
        draft.tagged = match draft.tagged {
            Some(_) => None,
            None => Some(true),
        };
    }
}

fn read_template(path: &Path) -> Result<(MetadataTemplate, Option<String>), MetaError> {
    let template = load_template(path)?;
    let original_xmp = match photorig_meta::is_xmp_path(path) {
        true => Some(std::fs::read_to_string(path)?),
        false => None,
    };
    Ok((template, original_xmp))
}
