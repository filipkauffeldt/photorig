use rune::TextEdit;

use super::{DetailFilters, Filter, MarkFilter, State};
use crate::saved_filters::{SavedFilter, SentFilter};

pub(crate) struct SavedFilterEditor {
    pub(crate) open: bool,
    pub(crate) editing_index: Option<usize>,
    pub(crate) draft: SavedFilterDraft,
    pub(crate) camera_open: bool,
}

impl Default for SavedFilterEditor {
    fn default() -> Self {
        Self {
            open: false,
            editing_index: None,
            draft: SavedFilterDraft::blank(),
            camera_open: false,
        }
    }
}

pub(crate) struct SavedFilterDraft {
    pub(crate) name: TextEdit,
    pub(crate) marks: MarkFilter,
    pub(crate) sent: SentFilter,
    pub(crate) camera: Option<String>,
    pub(crate) search: TextEdit,
    pub(crate) details: DetailFilters,
}

impl SavedFilterDraft {
    pub(crate) fn blank() -> Self {
        Self {
            name: TextEdit::new(""),
            marks: MarkFilter::default(),
            sent: SentFilter::Any,
            camera: None,
            search: TextEdit::new(""),
            details: DetailFilters::default(),
        }
    }

    pub(crate) fn editing(saved: &SavedFilter) -> Self {
        let filter = saved.to_filter();
        Self {
            name: TextEdit::new(&saved.name),
            marks: filter.marks,
            sent: filter.sent,
            camera: filter.camera,
            search: TextEdit::new(&filter.search_text),
            details: filter.details,
        }
    }

    pub(crate) fn to_saved_filter(&self) -> SavedFilter {
        let filter = Filter {
            marks: self.marks.clone(),
            sent: self.sent,
            camera: self.camera.clone(),
            search_text: self.search.text.trim().to_owned(),
            details: self.details.clone(),
        };
        let preliminary = SavedFilter::from_filter(String::new(), &filter);
        let typed = self.name.text.trim();
        let name = match typed.is_empty() {
            true => preliminary.summary(),
            false => typed.to_owned(),
        };
        SavedFilter {
            name,
            ..preliminary
        }
    }
}

impl State {
    pub(crate) fn start_new_saved_filter(&mut self) {
        self.show_saved_filter_editor(SavedFilterEditor {
            open: true,
            editing_index: None,
            draft: SavedFilterDraft {
                // The editor cannot type a lens, ISO or time, so a new filter takes the applied ones.
                details: self.browsing.filter().details.clone(),
                ..SavedFilterDraft::blank()
            },
            camera_open: false,
        });
    }

    pub(crate) fn start_editing_saved_filter(&mut self, position: usize) {
        let Some(saved) = self.settings.saved_filters.get(position) else {
            return;
        };
        self.show_saved_filter_editor(SavedFilterEditor {
            open: true,
            editing_index: Some(position),
            draft: SavedFilterDraft::editing(saved),
            camera_open: false,
        });
    }

    fn show_saved_filter_editor(&mut self, editor: SavedFilterEditor) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.saved_filter_editor = editor;
        }
    }

    fn saved_filter_editor_mut(&mut self) -> Option<&mut SavedFilterEditor> {
        self.overlay
            .settings_window_mut()
            .map(|window| &mut window.saved_filter_editor)
    }

    pub(crate) fn remove_saved_filter(&mut self, position: usize) {
        if position >= self.settings.saved_filters.len() {
            return;
        }
        self.settings.saved_filters.remove(position);
        self.keep_the_saved_filter_editor_on_its_filter(position);
        self.save_settings();
        self.refresh_counts();
    }

    fn keep_the_saved_filter_editor_on_its_filter(&mut self, removed: usize) {
        let Some(editor) = self.saved_filter_editor_mut() else {
            return;
        };
        let Some(editing) = editor.editing_index else {
            return;
        };
        match editing.cmp(&removed) {
            std::cmp::Ordering::Equal => close_saved_filter_editor(editor),
            std::cmp::Ordering::Greater => editor.editing_index = Some(editing - 1),
            std::cmp::Ordering::Less => {}
        }
    }

    pub(crate) fn save_saved_filter_draft(&mut self) {
        let Some(editor) = self.saved_filter_editor_mut() else {
            return;
        };
        if !editor.open {
            return;
        }
        let saved = editor.draft.to_saved_filter();
        let editing_index = editor.editing_index;
        close_saved_filter_editor(editor);
        match editing_index {
            Some(position) if position < self.settings.saved_filters.len() => {
                self.settings.saved_filters[position] = saved;
            }
            _ => self.settings.saved_filters.push(saved),
        }
        self.save_settings();
        self.refresh_counts();
    }

    pub(crate) fn cancel_saved_filter_draft(&mut self) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            close_saved_filter_editor(editor);
        }
    }

    pub(crate) fn change_saved_filter_draft_marks(&mut self, change: impl FnOnce(&mut MarkFilter)) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            change(&mut editor.draft.marks);
        }
    }

    pub(crate) fn set_saved_filter_draft_sent(&mut self, sent: SentFilter) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            editor.draft.sent = sent;
        }
    }

    pub(crate) fn clear_saved_filter_draft_details(&mut self) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            editor.draft.details = DetailFilters::default();
        }
    }

    pub(crate) fn toggle_saved_filter_camera_menu(&mut self) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            editor.camera_open = !editor.camera_open;
        }
    }

    pub(crate) fn close_saved_filter_camera_menu(&mut self) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            editor.camera_open = false;
        }
    }

    pub(crate) fn set_saved_filter_draft_camera(&mut self, camera: Option<String>) {
        if let Some(editor) = self.saved_filter_editor_mut() {
            editor.draft.camera = camera;
            editor.camera_open = false;
        }
    }
}

fn close_saved_filter_editor(editor: &mut SavedFilterEditor) {
    editor.open = false;
    editor.editing_index = None;
    editor.camera_open = false;
}
