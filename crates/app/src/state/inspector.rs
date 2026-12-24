use std::collections::BTreeMap;

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::MetadataChange;
use rune::{InputCause, Key, KeyEvent};

use super::State;
use super::keyword_suggestions::{KeywordCounts, KeywordSuggestions};
use crate::metadata::{
    Field, FieldEditor, add_keyword, expansion_context, field_text, is_multiline,
    set_field_from_text, urgency_box,
};

struct TypingSession {
    field: Field,
    photo: ImageId,
}

pub(crate) struct Inspector {
    editors: BTreeMap<Field, FieldEditor>,
    typing: Option<TypingSession>,
    focused: Option<Field>,
    unresolved: BTreeMap<Field, Vec<String>>,
    hovered_star: Option<u8>,
    pub(crate) source_type_menu_open: bool,
    pub(super) keywords: KeywordSuggestions,
    pub(super) keyword_counts: KeywordCounts,
    pub(super) awaiting_fields_of: Option<ImageId>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            editors: Field::ALL
                .into_iter()
                .map(|field| (field, FieldEditor::default()))
                .collect(),
            typing: None,
            focused: None,
            unresolved: BTreeMap::new(),
            hovered_star: None,
            source_type_menu_open: false,
            keywords: KeywordSuggestions::default(),
            keyword_counts: KeywordCounts::default(),
            awaiting_fields_of: None,
        }
    }
}

impl Inspector {
    pub(crate) fn hovered_star(&self) -> Option<u8> {
        self.hovered_star
    }

    pub(crate) fn note_star_hover(&mut self, star: u8, inside: bool) {
        match inside {
            true => self.hovered_star = Some(star),
            false if self.hovered_star == Some(star) => self.hovered_star = None,
            false => {}
        }
    }

    pub(crate) fn editor(&self, field: Field) -> &FieldEditor {
        self.editors.get(&field).expect("every field has an editor")
    }

    pub(crate) fn editor_mut(&mut self, field: Field) -> &mut FieldEditor {
        self.editors
            .get_mut(&field)
            .expect("every field has an editor")
    }

    pub(crate) fn unresolved(&self, field: Field) -> &[String] {
        self.unresolved.get(&field).map_or(&[], Vec::as_slice)
    }

    fn show_photo(&mut self, fields: &MetadataFields) {
        self.unresolved.clear();
        self.source_type_menu_open = false;
        self.keywords.clear();
        for (&field, editor) in &mut self.editors {
            editor.show(&editor_content(field, fields));
        }
    }

    fn refresh(&mut self, fields: &MetadataFields) {
        let typed = self.typing.as_ref().map(|session| session.field);
        for (&field, editor) in &mut self.editors {
            if field != Field::Keywords && Some(field) != typed {
                editor.show_if_different(&field_text(field, fields));
            }
        }
    }

    pub(super) fn is_in_use(&self) -> bool {
        self.focused.is_some() || self.typing.is_some()
    }

    fn is_typing_about(&self, photo: Option<ImageId>) -> bool {
        self.typing
            .as_ref()
            .is_some_and(|session| Some(session.photo) == photo)
    }

    fn is_typing_in(&self, field: Field) -> bool {
        self.typing
            .as_ref()
            .is_some_and(|session| session.field == field)
    }
}

fn editor_content(field: Field, fields: &MetadataFields) -> String {
    match field {
        Field::Keywords => String::new(),
        _ => field_text(field, fields),
    }
}

impl State {
    pub(crate) fn current_photo(&self) -> Option<ImageId> {
        self.photos
            .record(self.browsing.cursor())
            .map(|record| record.id)
    }

    pub(crate) fn current_fields(&self) -> Option<&MetadataFields> {
        self.metadata.fields(self.current_photo()?)
    }

    pub(crate) fn show_current_photo_in_inspector(&mut self) {
        self.open_metadata_without_blocking(self.browsing.cursor());
        self.want_histogram_of_cursor();
        if self.inspector.is_typing_about(self.current_photo()) {
            self.refresh_inspector();
            return;
        }
        let fields = self.current_fields().cloned();
        self.inspector.awaiting_fields_of = match fields {
            Some(_) => None,
            None => self.current_photo(),
        };
        self.inspector.show_photo(&fields.unwrap_or_default());
    }

    pub(super) fn show_in_inspector_once_opened(&mut self, photo: ImageId) {
        let is_awaited = self.inspector.awaiting_fields_of == Some(photo);
        if !is_awaited || self.inspector.typing.is_some() {
            return;
        }
        let Some(fields) = self.metadata.fields(photo).cloned() else {
            return;
        };
        self.inspector.awaiting_fields_of = None;
        self.inspector.show_photo(&fields);
    }

    pub(super) fn typed_into(&self, index: usize) -> Option<MetadataChange> {
        let photo = self.photos.record(index)?.id;
        if !self.inspector.is_typing_about(Some(photo)) {
            return None;
        }
        self.metadata.typed_into(photo)
    }

    pub(super) fn type_again(&mut self, index: usize, typed: Option<MetadataChange>) {
        let Some(typed) = typed else {
            return;
        };
        if let Some(photo) = self.open_fields_of(index) {
            self.metadata.type_again(photo, &typed);
        }
    }

    pub(super) fn refresh_inspector(&mut self) {
        if let Some(fields) = self.current_fields().cloned() {
            self.inspector.refresh(&fields);
        }
    }

    pub(crate) fn field_focus_changed(&mut self, field: Field, focused: bool) {
        // why: the drawn field menu takes the focus, which a native menu leaves in the field.
        if !focused && self.menus.field_menu().is_some() {
            return;
        }
        if focused {
            self.browsing.leave_the_cursor_to_the_user();
            self.open_fields_of(self.browsing.cursor());
            self.inspector.focused = Some(field);
            self.reload_code_tables();
            return;
        }
        if self.inspector.focused == Some(field) {
            self.inspector.focused = None;
            self.metadata.look_at_captions_again();
        }
        if self.code_viewer_keeps_the_draft_of(field) {
            return;
        }
        self.leave_field(field);
    }

    pub(super) fn commit_open_field(&mut self) {
        self.keep_open_crop();
        match self.inspector.focused {
            Some(field) => self.leave_field(field),
            None => self.commit_typing(),
        }
    }

    pub(crate) fn focused_field(&self) -> Option<Field> {
        self.inspector.focused
    }

    fn leave_field(&mut self, field: Field) {
        match field {
            Field::Keywords => self.add_typed_keyword(),
            _ if self.inspector.is_typing_in(field) => self.expand_field(field),
            _ => {}
        }
        self.commit_typing();
    }

    pub(super) fn commit_typing(&mut self) {
        let Some(session) = self.inspector.typing.take() else {
            return;
        };
        self.metadata.commit_unsaved_fields(session.photo);
        if self.inspector.focused != Some(session.field) {
            self.refresh_inspector();
        }
    }

    fn begin_typing(&mut self, field: Field) {
        self.browsing.leave_the_cursor_to_the_user();
        if self.inspector.is_typing_in(field) {
            return;
        }
        self.commit_typing();
        self.open_fields_of(self.browsing.cursor());
        let Some(photo) = self.current_photo() else {
            return;
        };
        self.inspector.typing = self
            .metadata
            .is_open(photo)
            .then_some(TypingSession { field, photo });
    }

    pub(crate) fn field_typed(&mut self, field: Field, cause: Option<InputCause>) {
        self.begin_typing(field);
        self.inspector.unresolved.remove(&field);
        if field == Field::Keywords {
            self.refresh_keyword_suggestions();
        }
        let editor = self.inspector.editor_mut(field);
        editor.forget_replacement();
        if field == Field::Description {
            editor.replace_typed_code(self.metadata_tools.codes().set(), cause);
        }
        if field == Field::Urgency {
            self.keep_the_urgency_box_to_one_digit();
        }
        self.copy_editor_into_fields(field);
    }

    fn keep_the_urgency_box_to_one_digit(&mut self) {
        let held = self.current_fields().and_then(|fields| fields.urgency);
        let editor = self.inspector.editor_mut(Field::Urgency);
        let shown = urgency_box(&editor.text.text, held);
        if editor.text.text != shown {
            editor.show(&shown);
            editor.text.set_caret(shown.len());
        }
    }

    fn copy_editor_into_fields(&mut self, field: Field) {
        if field == Field::Keywords {
            return;
        }
        let Some(photo) = self.current_photo() else {
            return;
        };
        let Some(fields) = self.metadata.unsaved_fields_mut(photo) else {
            return;
        };
        let typed = &self.inspector.editor(field).text.text;
        if field_text(field, fields) != *typed {
            set_field_from_text(field, fields, typed);
        }
    }

    pub(crate) fn field_key(&mut self, field: Field, event: &KeyEvent) -> bool {
        let mods = event.mods;
        let unmodified = !(mods.shift || mods.cmd || mods.alt || mods.ctrl);
        match event.key {
            Key::Command('z') if !mods.shift && !mods.alt => self.undo_code_replacement(field),
            Key::Command('z' | 'y') if !mods.alt => self.redo_code_replacement(field),
            Key::Escape if unmodified && field == Field::Keywords => {
                self.dismiss_keyword_suggestions()
            }
            Key::Down if unmodified && field == Field::Keywords => {
                self.move_keyword_suggestion(true)
            }
            Key::Up if unmodified && field == Field::Keywords => {
                self.move_keyword_suggestion(false)
            }
            Key::Enter if unmodified && field == Field::Keywords => {
                self.add_chosen_or_typed_keyword();
                true
            }
            Key::Enter if unmodified && is_multiline(field) => {
                self.insert_line_break(field);
                true
            }
            Key::Backspace if field == Field::Keywords => {
                self.remove_last_keyword_from_empty_input()
            }
            _ => false,
        }
    }

    pub(crate) fn choose_source_type(&mut self, uri: &str) {
        let field = Field::DigitalSourceType;
        self.begin_typing(field);
        self.inspector.editor_mut(field).show(uri);
        self.copy_editor_into_fields(field);
        self.commit_typing();
    }

    fn undo_code_replacement(&mut self, field: Field) -> bool {
        self.begin_typing(field);
        let undone = self.inspector.editor_mut(field).undo_replacement();
        if undone {
            self.copy_editor_into_fields(field);
        }
        undone
    }

    fn redo_code_replacement(&mut self, field: Field) -> bool {
        self.begin_typing(field);
        let redone = self.inspector.editor_mut(field).redo_replacement();
        if redone {
            self.copy_editor_into_fields(field);
        }
        redone
    }

    fn insert_line_break(&mut self, field: Field) {
        self.begin_typing(field);
        self.inspector.editor_mut(field).text.insert("\n");
        self.field_typed(field, None);
    }

    pub(crate) fn expand_focused_field(&mut self) -> bool {
        let Some(field) = self.inspector.focused else {
            return false;
        };
        self.expand_field(field);
        true
    }

    pub(crate) fn expand_field(&mut self, field: Field) {
        self.begin_typing(field);
        let Some(record) = self.photos.record(self.browsing.cursor()) else {
            return;
        };
        let Some(fields) = self.metadata.fields(record.id) else {
            return;
        };
        let context = expansion_context(record, fields);
        let unresolved = self
            .inspector
            .editor_mut(field)
            .expand_all(self.metadata_tools.codes().set(), &context);
        match unresolved.is_empty() {
            true => self.inspector.unresolved.remove(&field),
            false => self.inspector.unresolved.insert(field, unresolved),
        };
        self.copy_editor_into_fields(field);
    }

    pub(super) fn add_typed_keyword(&mut self) {
        if self.inspector.editor(Field::Keywords).text.text.is_empty() {
            return;
        }
        self.expand_field(Field::Keywords);
        let typed = self.inspector.editor(Field::Keywords).text.text.clone();
        self.change_keywords(|keywords| add_keyword(keywords, &typed));
        self.inspector.editor_mut(Field::Keywords).show("");
        self.inspector.keywords.clear();
    }

    pub(crate) fn remove_keyword(&mut self, position: usize) {
        self.change_keywords(|keywords| {
            if position < keywords.len() {
                keywords.remove(position);
            }
        });
    }

    fn remove_last_keyword_from_empty_input(&mut self) -> bool {
        if !self.inspector.editor(Field::Keywords).text.text.is_empty() {
            return false;
        }
        self.change_keywords(|keywords| {
            keywords.pop();
        });
        true
    }

    pub(super) fn change_keywords(&mut self, change: impl FnOnce(&mut Vec<String>)) {
        self.begin_typing(Field::Keywords);
        let Some(photo) = self.current_photo() else {
            return;
        };
        if let Some(fields) = self.metadata.unsaved_fields_mut(photo) {
            change(&mut fields.keywords);
        }
        self.commit_typing();
    }

    pub(crate) fn focus_field(&mut self, field: Field) -> bool {
        match field {
            Field::Description => self.focus_caption(),
            Field::Keywords => self.focus_keywords(),
            _ => self.focus_at_end(field),
        }
    }

    fn focus_at_end(&mut self, field: Field) -> bool {
        if !self.can_edit_fields() {
            return false;
        }
        let input = &mut self.inspector.editor_mut(field).text;
        input.set_caret(input.text.len());
        input.focused = true;
        true
    }

    fn can_edit_fields(&mut self) -> bool {
        self.open_fields_of(self.browsing.cursor());
        self.browsing.focused_index().is_some()
            && !self.browsing.has_several_selected()
            && self.current_fields().is_some()
    }

    pub(crate) fn focus_caption(&mut self) -> bool {
        if !self.can_edit_fields() {
            return false;
        }
        self.show_metadata_panel();
        let caption = &mut self.inspector.editor_mut(Field::Description).text;
        let caret = self.settings.caption_start.caret_position(&caption.text);
        caption.set_caret(caret);
        caption.focused = true;
        true
    }

    pub(crate) fn focus_keywords(&mut self) -> bool {
        if !self.can_edit_fields() {
            return false;
        }
        self.show_metadata_panel();
        self.add_typed_keyword();
        self.inspector.editor_mut(Field::Keywords).text.focused = true;
        true
    }
}
