use cull_core::Action;
use cull_transfer::{Protocol, ServerIdentity};
use rune::{Chord, KeyEvent, TextEdit, Tx};
use rune_kit::NumberFieldState;

use super::State;
use super::resize_choice::ResizeChoice;
use crate::chords::chord_from_event;
use crate::keys::Keys;
use crate::settings::CopyFields;
use crate::settings::{PairFile, SavedUploadOptions};
use crate::upload::connection_test::TrustPrompt;
use cull_meta::FieldName;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Overlay {
    #[default]
    None,
    Shortcuts,
    Settings,
    Ingest,
    QuitConfirmation,
    ConfirmDelete,
    Rename,
    ShiftTime,
    UploadDialog,
    Export,
    CopyFields,
    TemplatePicker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Ingest,
    Metadata,
    Keyboard,
    Upload,
    Editor,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Capture {
    #[default]
    Idle,
    Recording(Action),
    Conflict {
        action: Action,
        chord: Chord,
        holder: Action,
    },
}

pub(crate) struct SettingsWindow {
    pub(crate) tab: SettingsTab,
    pub(crate) capture: Capture,
    pub(crate) action_search: TextEdit,
    pub(crate) editor_command: TextEdit,
    pub(crate) editor_arguments: TextEdit,
    pub(crate) upload: UploadSettingsWindow,
}

impl Default for SettingsWindow {
    fn default() -> Self {
        Self {
            tab: SettingsTab::General,
            capture: Capture::Idle,
            action_search: TextEdit::new(""),
            editor_command: TextEdit::new(""),
            editor_arguments: TextEdit::new(""),
            upload: UploadSettingsWindow::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum ConnectionTest {
    #[default]
    Idle,
    Running,
    Connected(Option<ServerIdentity>),
    Untrusted(TrustPrompt),
    Failed(String),
}

pub(crate) struct UploadSettingsWindow {
    pub(crate) draft: PresetDraft,
    pub(crate) editing: bool,
}

impl Default for UploadSettingsWindow {
    fn default() -> Self {
        Self {
            draft: PresetDraft::blank(),
            editing: false,
        }
    }
}

pub(crate) struct PresetDraft {
    pub(crate) id: String,
    pub(crate) pinned_certificate: Option<String>,
    pub(crate) pinned_host: String,
    pub(crate) original_name: Option<String>,
    pub(crate) name: TextEdit,
    pub(crate) protocol: Protocol,
    pub(crate) host: TextEdit,
    pub(crate) port: NumberFieldState,
    pub(crate) user: TextEdit,
    pub(crate) password: TextEdit,
    pub(crate) key_file: TextEdit,
    pub(crate) remote_directory: TextEdit,
    pub(crate) passive_mode: bool,
    pub(crate) auto_send_tagged: bool,
    pub(crate) include_xmp_sidecar: bool,
    pub(crate) default_destination: bool,
    pub(crate) test: ConnectionTest,
}

impl PresetDraft {
    pub(crate) fn blank() -> Self {
        Self {
            id: cull_transfer::fresh_preset_id(),
            pinned_certificate: None,
            pinned_host: String::new(),
            original_name: None,
            name: TextEdit::new(""),
            protocol: Protocol::Ftp,
            host: TextEdit::new(""),
            port: NumberFieldState::empty(),
            user: TextEdit::new(""),
            password: TextEdit::new(""),
            key_file: TextEdit::new(""),
            remote_directory: TextEdit::new(""),
            passive_mode: true,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
            test: ConnectionTest::Idle,
        }
    }

    pub(crate) fn editing(preset: &cull_transfer::DestinationPreset) -> Self {
        let key_file_path = match &preset.auth {
            cull_transfer::AuthMethod::KeyFile { path } => path.clone(),
            cull_transfer::AuthMethod::Password => String::new(),
        };
        Self {
            id: preset.keychain_account().to_owned(),
            pinned_certificate: preset.pinned_certificate.clone(),
            pinned_host: preset.host.clone(),
            original_name: Some(preset.name.clone()),
            name: TextEdit::new(&preset.name),
            protocol: preset.protocol,
            host: TextEdit::new(&preset.host),
            port: NumberFieldState::new(preset.port.map(f64::from)),
            user: TextEdit::new(&preset.user),
            password: TextEdit::new(""),
            key_file: TextEdit::new(&key_file_path),
            remote_directory: TextEdit::new(&preset.remote_directory),
            passive_mode: preset.passive_mode,
            auto_send_tagged: preset.auto_send_tagged,
            include_xmp_sidecar: preset.include_xmp_sidecar,
            default_destination: preset.default_destination,
            test: ConnectionTest::Idle,
        }
    }
}

pub(crate) struct UploadDialog {
    pub(crate) destination: Option<String>,
    pub(crate) destination_open: bool,
    pub(crate) pair_file: PairFile,
    pub(crate) rename: TextEdit,
    pub(crate) resize: ResizeChoice,
}

impl UploadDialog {
    pub(crate) fn remembered(
        destination: Option<String>,
        pair_file: PairFile,
        options: &SavedUploadOptions,
    ) -> Self {
        Self {
            destination,
            destination_open: false,
            pair_file,
            rename: TextEdit::new(&options.rename_template),
            resize: ResizeChoice::remembered(options.resize_long_edge),
        }
    }

    pub(crate) fn use_options(&mut self, options: &SavedUploadOptions) {
        self.rename = TextEdit::new(&options.rename_template);
        self.resize = ResizeChoice::remembered(options.resize_long_edge);
    }

    pub(crate) fn options(&self) -> SavedUploadOptions {
        SavedUploadOptions {
            rename_template: self.rename.text.trim().to_owned(),
            resize_long_edge: self.resize.pixels(),
        }
    }
}

pub(crate) struct ExportDialog {
    pub(crate) folder: Option<std::path::PathBuf>,
    pub(crate) rename: TextEdit,
    pub(crate) resize: ResizeChoice,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            folder: None,
            rename: TextEdit::new(""),
            resize: ResizeChoice::off(),
        }
    }
}

impl State {
    pub(crate) fn open_settings(&mut self, tab: SettingsTab) {
        self.overlay = Overlay::Settings;
        self.reset_ingest_form();
        self.settings_window = SettingsWindow {
            tab,
            editor_command: TextEdit::new(&self.settings.editor.command),
            editor_arguments: TextEdit::new(&self.settings.editor.arguments),
            ..SettingsWindow::default()
        };
    }

    pub(crate) fn open_upload_dialog(&mut self) -> bool {
        if self.focused_index().is_none() {
            return false;
        }
        let destination = self.default_destination_name();
        let options = self.saved_upload_options(destination.as_deref());
        let pair_file = self.settings.uploads.pair_file;
        self.overlay = Overlay::UploadDialog;
        self.upload_dialog = UploadDialog::remembered(destination, pair_file, &options);
        true
    }

    pub(crate) fn toggle_uploads_panel(&mut self) {
        self.uploads_panel_open = !self.uploads_panel_open;
    }

    pub(crate) fn open_export_dialog(&mut self) -> bool {
        if self.focused_index().is_none() {
            return false;
        }
        self.overlay = Overlay::Export;
        self.export_dialog = ExportDialog::default();
        true
    }

    pub(crate) fn show_settings_tab(&mut self, tab: SettingsTab) {
        self.settings_window.tab = tab;
        self.settings_window.capture = Capture::Idle;
        self.reset_ingest_form();
    }

    pub(crate) fn open_copy_fields(&mut self) {
        self.commit_open_field();
        self.overlay = Overlay::CopyFields;
    }

    pub(crate) fn toggle_copy_field(&mut self, field: FieldName) {
        self.settings.copy_fields.toggle(field);
        self.save_settings();
    }

    pub(crate) fn set_copy_fields(&mut self, fields: CopyFields) {
        self.settings.copy_fields = fields;
        self.save_settings();
    }

    pub(crate) fn close_overlay(&mut self) {
        self.overlay = Overlay::None;
        self.settings_window.capture = Capture::Idle;
    }

    pub(crate) fn is_recording_a_chord(&self) -> bool {
        self.overlay == Overlay::Settings
            && matches!(self.settings_window.capture, Capture::Recording(_))
    }

    pub(crate) fn start_recording(&mut self, action: Action) {
        self.settings_window.capture = Capture::Recording(action);
    }

    pub(crate) fn cancel_recording(&mut self) {
        self.settings_window.capture = Capture::Idle;
    }

    pub(crate) fn record_chord(&mut self, event: &KeyEvent, transaction: &Tx) {
        let Capture::Recording(action) = self.settings_window.capture else {
            return;
        };
        let Some(chord) = chord_from_event(event, transaction) else {
            return;
        };
        match self
            .keys
            .action_with(chord)
            .filter(|&holder| holder != action)
        {
            Some(holder) => {
                self.settings_window.capture = Capture::Conflict {
                    action,
                    chord,
                    holder,
                };
            }
            None => self.bind(action, chord),
        }
    }

    pub(crate) fn replace_conflicting_binding(&mut self) {
        if let Capture::Conflict { action, chord, .. } = self.settings_window.capture {
            self.bind(action, chord);
        }
    }

    pub(crate) fn reset_keymap(&mut self) {
        self.settings_window.capture = Capture::Idle;
        self.keys = Keys::new(None);
        self.save_keymap();
    }

    fn bind(&mut self, action: Action, chord: Chord) {
        self.settings_window.capture = Capture::Idle;
        self.keys = self.keys.rebound(action, chord);
        self.save_keymap();
    }

    fn save_keymap(&mut self) {
        if !self.keymap_problems.is_empty()
            && let Err(error) = self.config.back_up_keymap()
        {
            self.report_problem("Keymap not saved", &error);
            return;
        }
        self.keymap_problems.clear();
        if let Err(error) = self.config.save_keymap(&self.keys.user_toml()) {
            self.report_problem("Keymap not saved", &error);
        }
    }
}
