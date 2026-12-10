use rune::TextEdit;

use super::{Filter, MarkFilter, State};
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
}

impl SavedFilterDraft {
    pub(crate) fn blank() -> Self {
        Self {
            name: TextEdit::new(""),
            marks: MarkFilter::default(),
            sent: SentFilter::Any,
            camera: None,
            search: TextEdit::new(""),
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
        }
    }

    pub(crate) fn to_saved_filter(&self) -> SavedFilter {
        let filter = Filter {
            marks: self.marks.clone(),
            sent: self.sent,
            camera: self.camera.clone(),
            search_text: self.search.text.trim().to_owned(),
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
        self.settings_window.saved_filter_editor = SavedFilterEditor {
            open: true,
            editing_index: None,
            draft: SavedFilterDraft::blank(),
            camera_open: false,
        };
    }

    pub(crate) fn start_editing_saved_filter(&mut self, position: usize) {
        let Some(saved) = self.settings.saved_filters.get(position) else {
            return;
        };
        self.settings_window.saved_filter_editor = SavedFilterEditor {
            open: true,
            editing_index: Some(position),
            draft: SavedFilterDraft::editing(saved),
            camera_open: false,
        };
    }

    pub(crate) fn remove_saved_filter(&mut self, position: usize) {
        if position >= self.settings.saved_filters.len() {
            return;
        }
        self.settings.saved_filters.remove(position);
        let editor = &mut self.settings_window.saved_filter_editor;
        if let Some(editing) = editor.editing_index {
            match editing.cmp(&position) {
                std::cmp::Ordering::Equal => {
                    editor.open = false;
                    editor.editing_index = None;
                    editor.camera_open = false;
                }
                std::cmp::Ordering::Greater => editor.editing_index = Some(editing - 1),
                std::cmp::Ordering::Less => {}
            }
        }
        self.save_settings();
        self.refresh_counts();
    }

    pub(crate) fn save_saved_filter_draft(&mut self) {
        let editor = &mut self.settings_window.saved_filter_editor;
        if !editor.open {
            return;
        }
        let saved = editor.draft.to_saved_filter();
        match editor.editing_index {
            Some(position) if position < self.settings.saved_filters.len() => {
                self.settings.saved_filters[position] = saved;
            }
            _ => self.settings.saved_filters.push(saved),
        }
        editor.open = false;
        editor.editing_index = None;
        editor.camera_open = false;
        self.save_settings();
        self.refresh_counts();
    }

    pub(crate) fn cancel_saved_filter_draft(&mut self) {
        let editor = &mut self.settings_window.saved_filter_editor;
        editor.open = false;
        editor.editing_index = None;
        editor.camera_open = false;
    }

    pub(crate) fn change_saved_filter_draft_marks(&mut self, change: impl FnOnce(&mut MarkFilter)) {
        change(&mut self.settings_window.saved_filter_editor.draft.marks);
    }

    pub(crate) fn set_saved_filter_draft_sent(&mut self, sent: SentFilter) {
        self.settings_window.saved_filter_editor.draft.sent = sent;
    }

    pub(crate) fn toggle_saved_filter_camera_menu(&mut self) {
        let open = &mut self.settings_window.saved_filter_editor.camera_open;
        *open = !*open;
    }

    pub(crate) fn close_saved_filter_camera_menu(&mut self) {
        self.settings_window.saved_filter_editor.camera_open = false;
    }

    pub(crate) fn set_saved_filter_draft_camera(&mut self, camera: Option<String>) {
        self.settings_window.saved_filter_editor.draft.camera = camera;
        self.settings_window.saved_filter_editor.camera_open = false;
    }
}
