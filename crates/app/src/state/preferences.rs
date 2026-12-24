use std::path::PathBuf;

use rune::{TextEdit, Tx};

use super::{State, ViewMode};
use crate::info_rows::InfoRow;
use crate::panels::PanelEdge;
use crate::settings::{
    MultipleFolders, NameKind, NameTruncation, PairFile, Settings, SortOrder, SwitcherLimit,
};

impl State {
    pub(crate) fn resize_panel(&mut self, edge: PanelEdge, length: f32) {
        self.window.panels.set_length(edge, length);
    }

    pub(crate) fn reset_panel(&mut self, edge: PanelEdge) {
        self.resize_panel(edge, edge.default_length());
    }

    pub(crate) fn keep_panel_sizes(&mut self) {
        self.save_panels();
    }

    pub(crate) fn toggle_both_panels(&mut self, transaction: &mut Tx) {
        self.window.panels.toggle_both();
        self.apply_panel_change(transaction);
    }

    pub(crate) fn toggle_sidebar(&mut self, transaction: &mut Tx) {
        self.window.panels.sidebar = !self.window.panels.sidebar;
        self.apply_panel_change(transaction);
    }

    pub(crate) fn toggle_metadata_panel(&mut self, transaction: &mut Tx) {
        self.window.panels.metadata = !self.window.panels.metadata;
        self.open_summarized_selection();
        self.apply_panel_change(transaction);
    }

    pub(crate) fn show_metadata_panel(&mut self) {
        if !self.window.panels.metadata {
            self.window.panels.metadata = true;
            self.open_summarized_selection();
            self.save_panels();
        }
    }

    pub(crate) fn toggle_auto_advance(&mut self) {
        self.settings.general.auto_advance = !self.settings.general.auto_advance;
        self.save_settings();
    }

    pub(crate) fn toggle_show_crop(&mut self) {
        self.settings.general.show_crop = !self.settings.general.show_crop;
        self.save_settings();
    }

    pub(crate) fn toggle_show_focus_point(&mut self) {
        self.settings.general.show_focus_point = !self.settings.general.show_focus_point;
        self.save_settings();
    }

    pub(crate) fn toggle_show_focus_peaking(&mut self) {
        self.settings.general.show_focus_peaking = !self.settings.general.show_focus_peaking;
        self.save_settings();
        if self.browsing.view_mode() != ViewMode::Grid {
            self.load_loupe_window();
        }
    }

    pub(crate) fn set_check_spelling(&mut self, on: bool) {
        self.settings.general.check_spelling = on;
        self.save_settings();
    }

    pub(crate) fn keep_spelling_languages(&mut self, languages: Vec<String>) {
        self.settings.general.spelling_languages = languages;
        self.save_settings();
    }

    pub(crate) fn add_spelling_word(&mut self, word: &str) {
        rune::spell::learn(word);
        let words = &mut self.settings.general.added_words;
        // why: Windows and macOS keep learned words themselves; Linux holds them until exit.
        if cfg!(target_os = "linux") && !words.iter().any(|added| added == word) {
            words.push(word.to_owned());
            self.save_settings();
        }
    }

    pub(crate) fn toggle_info_row(&mut self, row: InfoRow) {
        self.settings.general.hidden_info_rows.toggle(row);
        self.save_settings();
        self.want_histogram_of_cursor();
    }

    pub(crate) fn toggle_cameras_in_sidebar(&mut self) {
        self.settings.general.show_cameras_in_sidebar =
            !self.settings.general.show_cameras_in_sidebar;
        self.save_settings();
    }

    pub(crate) fn toggle_filters_in_sidebar(&mut self) {
        self.settings.general.show_filters_in_sidebar =
            !self.settings.general.show_filters_in_sidebar;
        self.save_settings();
    }

    pub(crate) fn sort_by(&mut self, sort: SortOrder, transaction: &mut Tx) {
        self.settings.general.sort = sort;
        self.save_settings();
        self.refresh_order(transaction);
    }

    pub(crate) fn show_multiple_folders(&mut self, mode: MultipleFolders, transaction: &mut Tx) {
        self.close_multiple_folders_menu();
        self.settings.general.multiple_folders = mode;
        self.save_settings();
        self.refresh_order(transaction);
    }

    pub(crate) fn toggle_multiple_folders_menu(&mut self) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.multiple_folders_open = !window.multiple_folders_open;
        }
    }

    pub(crate) fn close_multiple_folders_menu(&mut self) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.multiple_folders_open = false;
        }
    }

    pub(crate) fn limit_the_switcher(&mut self, limit: SwitcherLimit) {
        self.show_the_switcher_limit(limit);
        self.apply_switcher_limit(limit);
    }

    pub(crate) fn apply_the_typed_switcher_limit(&mut self) {
        let typed = self
            .overlay
            .settings_window()
            .and_then(|window| SwitcherLimit::typed(&window.switcher_limit.text));
        if let Some(limit) = typed {
            self.apply_switcher_limit(limit);
        }
    }

    pub(crate) fn finish_typing_the_switcher_limit(&mut self) {
        self.apply_the_typed_switcher_limit();
        self.show_the_switcher_limit(self.settings.general.folders_in_switcher);
    }

    fn show_the_switcher_limit(&mut self, limit: SwitcherLimit) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.switcher_limit = TextEdit::new(limit.name());
        }
    }

    fn apply_switcher_limit(&mut self, limit: SwitcherLimit) {
        if self.settings.general.folders_in_switcher == limit {
            return;
        }
        self.settings.general.folders_in_switcher = limit;
        self.save_settings();
        self.refresh_the_switcher_preview();
    }

    pub(crate) fn truncate_names(&mut self, names: NameKind, truncation: NameTruncation) {
        self.close_truncation_menu();
        self.settings.general.truncate_names(names, truncation);
        self.save_settings();
    }

    pub(crate) fn toggle_truncation_menu(&mut self, names: NameKind) {
        let Some(window) = self.overlay.settings_window_mut() else {
            return;
        };
        window.truncation_menu = match window.truncation_menu {
            Some(open) if open == names => None,
            _ => Some(names),
        };
    }

    pub(crate) fn close_truncation_menu(&mut self) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.truncation_menu = None;
        }
    }

    pub(crate) fn toggle_sort(&mut self, transaction: &mut Tx) {
        self.sort_by(self.settings.general.sort.next(), transaction);
    }

    pub(crate) fn toggle_reverse_sort(&mut self, transaction: &mut Tx) {
        self.settings.general.reverse_sort = !self.settings.general.reverse_sort;
        self.save_settings();
        self.refresh_order(transaction);
    }

    pub(crate) fn typed_editor_command(&self) -> Option<String> {
        self.overlay
            .settings_window()
            .map(|window| window.editor_command.text.clone())
    }

    pub(crate) fn typed_editor_arguments(&self) -> Option<String> {
        self.overlay
            .settings_window()
            .map(|window| window.editor_arguments.text.clone())
    }

    pub(crate) fn show_the_editor_command(&mut self, command: &str) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.editor_command = TextEdit::new(command);
        }
    }

    pub(crate) fn set_editor_command(&mut self, command: String) {
        self.settings.editor.command = command;
        self.save_settings();
    }

    pub(crate) fn set_editor_arguments(&mut self, arguments: String) {
        self.settings.editor.arguments = arguments;
        self.save_settings();
    }

    pub(crate) fn set_editor_pair_file(&mut self, send: PairFile) {
        self.settings.editor.send = send;
        self.save_settings();
    }

    pub(crate) fn add_code_replacement_file(&mut self, file: PathBuf) {
        if !self.settings.code_replacement_files.contains(&file) {
            self.settings.code_replacement_files.push(file);
            self.save_metadata_settings();
        }
    }

    pub(crate) fn remove_code_replacement_file(&mut self, position: usize) {
        if position < self.settings.code_replacement_files.len() {
            self.settings.code_replacement_files.remove(position);
            self.save_metadata_settings();
        }
    }

    pub(crate) fn set_metadata_template(&mut self, template: Option<PathBuf>) {
        self.metadata_tools.active_template_file = template;
        self.save_active_template();
        self.apply_metadata_settings();
    }

    fn save_metadata_settings(&mut self) {
        self.save_settings();
        self.apply_metadata_settings();
    }

    fn apply_panel_change(&mut self, transaction: &mut Tx) {
        self.save_panels();
        self.reveal_cursor_in_grid(transaction);
    }
}

impl Settings {
    pub(crate) fn shows_info_row(&self, row: InfoRow) -> bool {
        self.general.hidden_info_rows.shows(row)
    }
}
