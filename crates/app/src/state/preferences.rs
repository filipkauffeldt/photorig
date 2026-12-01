use std::path::PathBuf;

use rune::Tx;

use super::State;
use crate::settings::{PairFile, SortOrder};

impl State {
    pub(crate) fn save_settings(&mut self) {
        if let Err(error) = self.config.save_settings(&self.settings) {
            self.report_problem("Settings not saved", &error);
        }
    }

    pub(crate) fn toggle_both_panels(&mut self, transaction: &mut Tx) {
        self.settings.panels.toggle_both();
        self.apply_panel_change(transaction);
    }

    pub(crate) fn toggle_sidebar(&mut self, transaction: &mut Tx) {
        self.settings.panels.sidebar = !self.settings.panels.sidebar;
        self.apply_panel_change(transaction);
    }

    pub(crate) fn toggle_metadata_panel(&mut self, transaction: &mut Tx) {
        self.settings.panels.metadata = !self.settings.panels.metadata;
        self.apply_panel_change(transaction);
    }

    pub(crate) fn show_metadata_panel(&mut self) {
        if !self.settings.panels.metadata {
            self.settings.panels.metadata = true;
            self.save_settings();
        }
    }

    pub(crate) fn toggle_auto_advance(&mut self) {
        self.settings.general.auto_advance = !self.settings.general.auto_advance;
        self.save_settings();
    }

    pub(crate) fn sort_by(&mut self, sort: SortOrder, transaction: &mut Tx) {
        self.settings.general.sort = sort;
        self.save_settings();
        self.refresh_order(transaction);
    }

    pub(crate) fn toggle_sort(&mut self, transaction: &mut Tx) {
        let next = match self.settings.general.sort {
            SortOrder::CaptureTime => SortOrder::Filename,
            SortOrder::Filename => SortOrder::CaptureTime,
        };
        self.sort_by(next, transaction);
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
        self.settings.metadata_template = template;
        self.save_metadata_settings();
    }

    fn save_metadata_settings(&mut self) {
        self.save_settings();
        self.apply_metadata_settings();
    }

    fn apply_panel_change(&mut self, transaction: &mut Tx) {
        self.save_settings();
        self.reveal_cursor_in_grid(transaction);
    }
}
