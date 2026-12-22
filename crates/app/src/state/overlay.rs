use photorig_core::Action;
use photorig_transfer::{Protocol, ServerIdentity};
use rune::{Chord, KeyEvent, TextEdit, Tx};
use rune_kit::NumberFieldState;

use super::TemplateEditor;
use super::about::AboutTab;
use super::caption_start::caption_start_inputs;
use super::code_viewer::CodeViewer;
use super::find_replace::FindReplace;
use super::resize_choice::ResizeChoice;
use super::send_options_draft::SendOptionsDraft;
use super::settings_keys::SettingsKeys;
use super::{DiscardQuestion, SavedFilterEditor, State, SwitcherCard};
use crate::chords::chord_from_event;
use crate::problem::Problem;
use crate::send::SendOptions;
use crate::settings::{CopyFields, NameKind, SwitcherLimit};
use crate::upload::connection_test::TrustPrompt;
use photorig_meta::FieldName;

#[derive(Default)]
pub(crate) enum Overlay {
    #[default]
    None,
    Shortcuts,
    Settings(Box<SettingsWindow>),
    Ingest,
    QuitConfirmation,
    ConfirmDelete,
    ConfirmCloseAll,
    ConfirmDiscard(DiscardQuestion),
    Rename(Box<RenameWindow>),
    ShiftTime(Box<ShiftWindow>),
    FindReplace(Box<FindReplace>),
    CodeViewer(Box<CodeViewer>),
    UploadDialog(Box<UploadDialog>),
    Export(Box<ExportDialog>),
    CopyFields,
    Filters,
    BatchJobs,
    TemplatePicker,
    TemplateEditor(Box<TemplateEditor>),
    FolderSwitcher,
    UpdateQuestion,
    ReleaseNotes,
}

impl Overlay {
    fn upload_dialog(&self) -> Option<&UploadDialog> {
        match self {
            Overlay::UploadDialog(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn upload_dialog_mut(&mut self) -> Option<&mut UploadDialog> {
        match self {
            Overlay::UploadDialog(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn template_editor(&self) -> Option<&TemplateEditor> {
        match self {
            Overlay::TemplateEditor(editor) => Some(editor),
            _ => None,
        }
    }

    fn template_editor_mut(&mut self) -> Option<&mut TemplateEditor> {
        match self {
            Overlay::TemplateEditor(editor) => Some(editor),
            _ => None,
        }
    }

    fn settings_window(&self) -> Option<&SettingsWindow> {
        match self {
            Overlay::Settings(window) => Some(window),
            _ => None,
        }
    }

    fn settings_window_mut(&mut self) -> Option<&mut SettingsWindow> {
        match self {
            Overlay::Settings(window) => Some(window),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RenameWindow {
    pub(crate) template: TextEdit,
}

impl RenameWindow {
    pub(crate) fn seeded(seed: &str) -> Self {
        Self {
            template: TextEdit::new(seed),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ShiftWindow {
    pub(crate) backwards: bool,
    pub(crate) hours: TextEdit,
    pub(crate) minutes: TextEdit,
    pub(crate) seconds: TextEdit,
}

impl Default for ShiftWindow {
    fn default() -> Self {
        Self {
            backwards: false,
            hours: TextEdit::new("0"),
            minutes: TextEdit::new("0"),
            seconds: TextEdit::new("0"),
        }
    }
}

impl ShiftWindow {
    pub(crate) fn offset_seconds(&self) -> i64 {
        let sign = match self.backwards {
            true => -1,
            false => 1,
        };
        sign * (seconds_of(&self.hours.text, 999) * 3600
            + seconds_of(&self.minutes.text, 59) * 60
            + seconds_of(&self.seconds.text, 59))
    }
}

fn seconds_of(text: &str, most: i64) -> i64 {
    text.trim()
        .chars()
        .take(3)
        .filter(|character| character.is_ascii_digit())
        .collect::<String>()
        .parse::<i64>()
        .map(|value| value.min(most))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Display,
    Ingest,
    Metadata,
    Keyboard,
    Upload,
    Editor,
    About,
}

impl SettingsTab {
    const IN_ORDER: [SettingsTab; 8] = [
        SettingsTab::General,
        SettingsTab::Display,
        SettingsTab::Ingest,
        SettingsTab::Metadata,
        SettingsTab::Keyboard,
        SettingsTab::Upload,
        SettingsTab::Editor,
        SettingsTab::About,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            SettingsTab::General => "tab-general",
            SettingsTab::Display => "tab-display",
            SettingsTab::Ingest => "tab-ingest",
            SettingsTab::Metadata => "tab-metadata",
            SettingsTab::Keyboard => "tab-keyboard",
            SettingsTab::Upload => "tab-upload",
            SettingsTab::Editor => "tab-editor",
            SettingsTab::About => "tab-about",
        }
    }

    pub(crate) fn next(self) -> Self {
        let position = self.position();
        Self::IN_ORDER.get(position + 1).copied().unwrap_or(self)
    }

    pub(crate) fn previous(self) -> Self {
        let position = self.position();
        position
            .checked_sub(1)
            .and_then(|earlier| Self::IN_ORDER.get(earlier).copied())
            .unwrap_or(self)
    }

    fn position(self) -> usize {
        Self::IN_ORDER
            .iter()
            .position(|&tab| tab == self)
            .expect("every tab is in the tab order")
    }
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
    pub(crate) caption_start_inputs: Vec<TextEdit>,
    pub(crate) upload: UploadSettingsWindow,
    pub(crate) multiple_folders_open: bool,
    pub(crate) switcher_limit: TextEdit,
    pub(crate) switcher_preview: Vec<SwitcherCard>,
    pub(crate) truncation_menu: Option<NameKind>,
    pub(crate) saved_filter_editor: SavedFilterEditor,
    pub(crate) keys: SettingsKeys,
    pub(crate) about: AboutTab,
}

impl SettingsWindow {
    pub(crate) fn has_an_open_menu(&self) -> bool {
        self.multiple_folders_open
            || self.truncation_menu.is_some()
            || self.saved_filter_editor.camera_open
    }
}

impl Default for SettingsWindow {
    fn default() -> Self {
        Self {
            tab: SettingsTab::General,
            capture: Capture::Idle,
            action_search: TextEdit::new(""),
            editor_command: TextEdit::new(""),
            editor_arguments: TextEdit::new(""),
            caption_start_inputs: Vec::new(),
            upload: UploadSettingsWindow::default(),
            multiple_folders_open: false,
            switcher_limit: TextEdit::new(SwitcherLimit::default().name()),
            switcher_preview: Vec::new(),
            truncation_menu: None,
            saved_filter_editor: SavedFilterEditor::default(),
            keys: SettingsKeys::InTheTabs,
            about: AboutTab::default(),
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
    Failed(Problem),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignInChoice {
    Password,
    KeyFile,
    SshAgent,
}

#[derive(Clone)]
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
    sign_in: SignInChoice,
    pub(crate) password: TextEdit,
    pub(crate) key_file: TextEdit,
    pub(crate) passphrase: TextEdit,
    pub(crate) remote_directory: TextEdit,
    pub(crate) passive_mode: bool,
    pub(crate) auto_send_tagged: bool,
    pub(crate) include_xmp_sidecar: bool,
    pub(crate) default_destination: bool,
    pub(crate) options: SendOptionsDraft,
    pub(crate) test: ConnectionTest,
}

impl PresetDraft {
    pub(crate) fn blank() -> Self {
        Self {
            id: photorig_transfer::fresh_preset_id(),
            pinned_certificate: None,
            pinned_host: String::new(),
            original_name: None,
            name: TextEdit::new(""),
            protocol: Protocol::Ftp,
            host: TextEdit::new(""),
            port: NumberFieldState::empty(),
            user: TextEdit::new(""),
            sign_in: SignInChoice::Password,
            password: TextEdit::new(""),
            key_file: TextEdit::new(""),
            passphrase: TextEdit::new(""),
            remote_directory: TextEdit::new(""),
            passive_mode: true,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
            options: SendOptionsDraft::from_options(&SendOptions::default()),
            test: ConnectionTest::Idle,
        }
    }

    pub(crate) fn editing(
        preset: &photorig_transfer::DestinationPreset,
        options: &SendOptions,
    ) -> Self {
        let (sign_in, key_file_path) = match &preset.auth {
            photorig_transfer::AuthMethod::Password => (SignInChoice::Password, String::new()),
            photorig_transfer::AuthMethod::KeyFile { path } => {
                (SignInChoice::KeyFile, path.clone())
            }
            photorig_transfer::AuthMethod::SshAgent => (SignInChoice::SshAgent, String::new()),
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
            sign_in,
            password: TextEdit::new(""),
            key_file: TextEdit::new(&key_file_path),
            passphrase: TextEdit::new(""),
            remote_directory: TextEdit::new(&preset.remote_directory),
            passive_mode: preset.passive_mode,
            auto_send_tagged: preset.auto_send_tagged,
            include_xmp_sidecar: preset.include_xmp_sidecar,
            default_destination: preset.default_destination,
            options: SendOptionsDraft::from_options(options),
            test: ConnectionTest::Idle,
        }
    }

    // Only SFTP has a choice, and the draft keeps it while another protocol is tried.
    pub(crate) fn sign_in(&self) -> SignInChoice {
        match self.protocol {
            Protocol::Sftp => self.sign_in,
            Protocol::Ftp | Protocol::Ftps => SignInChoice::Password,
        }
    }

    pub(crate) fn set_sign_in(&mut self, sign_in: SignInChoice) {
        self.sign_in = sign_in;
    }

    pub(crate) fn forget_the_typed_secrets(&mut self) {
        self.password = TextEdit::new("");
        self.passphrase = TextEdit::new("");
    }
}

pub(crate) struct UploadDialog {
    pub(crate) destination: Option<String>,
    pub(crate) destination_open: bool,
    pub(crate) options: SendOptionsDraft,
}

impl UploadDialog {
    pub(crate) fn remembered(destination: Option<String>, options: &SendOptions) -> Self {
        Self {
            destination,
            destination_open: false,
            options: SendOptionsDraft::from_options(options),
        }
    }

    pub(crate) fn use_options(&mut self, options: &SendOptions) {
        self.options = SendOptionsDraft::from_options(options);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExportDialog {
    pub(crate) folder: Option<std::path::PathBuf>,
    pub(crate) rename: TextEdit,
    pub(crate) resize: ResizeChoice,
    pub(crate) convert_to_srgb: bool,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            folder: None,
            rename: TextEdit::new(""),
            resize: ResizeChoice::off(),
            convert_to_srgb: false,
        }
    }
}

impl State {
    pub(crate) fn open_settings(&mut self, tab: SettingsTab) {
        self.reset_ingest_form();
        let window = SettingsWindow {
            tab,
            editor_command: TextEdit::new(&self.settings.editor.command),
            editor_arguments: TextEdit::new(&self.settings.editor.arguments),
            caption_start_inputs: caption_start_inputs(&self.settings.caption_start),
            switcher_limit: TextEdit::new(self.settings.general.folders_in_switcher.name()),
            ..SettingsWindow::default()
        };
        self.close_every_dialog();
        self.uploads_ui.forget_the_closed_trust_review();
        self.overlay = Overlay::Settings(Box::new(window));
        self.refresh_the_switcher_preview();
    }

    pub(crate) fn settings_window(&self) -> Option<&SettingsWindow> {
        self.find_in_the_stack(Overlay::settings_window)
    }

    pub(crate) fn settings_window_mut(&mut self) -> Option<&mut SettingsWindow> {
        self.find_in_the_stack_mut(Overlay::settings_window_mut)
    }

    pub(crate) fn preset_draft(&self) -> Option<&PresetDraft> {
        self.settings_window().map(|window| &window.upload.draft)
    }

    pub(crate) fn preset_draft_mut(&mut self) -> Option<&mut PresetDraft> {
        self.settings_window_mut()
            .map(|window| &mut window.upload.draft)
    }

    pub(crate) fn open_upload_dialog(&mut self) -> bool {
        if self.browsing.focused_index().is_none() {
            return false;
        }
        let destination = self.default_destination_name();
        let options = self.saved_upload_options(destination.as_deref());
        self.overlay =
            Overlay::UploadDialog(Box::new(UploadDialog::remembered(destination, &options)));
        true
    }

    pub(crate) fn upload_dialog(&self) -> Option<&UploadDialog> {
        self.find_in_the_stack(Overlay::upload_dialog)
    }

    pub(crate) fn upload_dialog_mut(&mut self) -> Option<&mut UploadDialog> {
        self.find_in_the_stack_mut(Overlay::upload_dialog_mut)
    }

    pub(crate) fn template_editor(&self) -> Option<&TemplateEditor> {
        self.find_in_the_stack(Overlay::template_editor)
    }

    pub(crate) fn template_editor_mut(&mut self) -> Option<&mut TemplateEditor> {
        self.find_in_the_stack_mut(Overlay::template_editor_mut)
    }

    pub(crate) fn toggle_upload_destination_menu(&mut self) {
        if let Some(dialog) = self.upload_dialog_mut() {
            dialog.destination_open = !dialog.destination_open;
        }
    }

    pub(crate) fn close_upload_destination_menu(&mut self) {
        if let Some(dialog) = self.upload_dialog_mut() {
            dialog.destination_open = false;
        }
    }

    pub(crate) fn open_export_dialog(&mut self) -> bool {
        if self.browsing.focused_index().is_none() {
            return false;
        }
        self.overlay = Overlay::Export(Box::default());
        true
    }

    pub(crate) fn export_dialog(&self) -> Option<&ExportDialog> {
        match &self.overlay {
            Overlay::Export(dialog) => Some(dialog),
            _ => None,
        }
    }

    pub(crate) fn export_rename_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay {
            Overlay::Export(dialog) => Some(&mut dialog.rename),
            _ => None,
        }
    }

    pub(crate) fn toggle_export_srgb(&mut self) {
        if let Overlay::Export(dialog) = &mut self.overlay {
            dialog.convert_to_srgb = !dialog.convert_to_srgb;
        }
    }

    pub(crate) fn set_export_folder(&mut self, folder: std::path::PathBuf) {
        if let Overlay::Export(dialog) = &mut self.overlay {
            dialog.folder = Some(folder);
        }
    }

    pub(crate) fn show_settings_tab(&mut self, tab: SettingsTab) {
        let Some(window) = self.settings_window_mut() else {
            return;
        };
        window.tab = tab;
        window.capture = Capture::Idle;
        window.saved_filter_editor.camera_open = false;
        self.reset_ingest_form();
        self.refresh_the_switcher_preview();
    }

    pub(crate) fn open_copy_fields(&mut self) {
        self.commit_open_field();
        self.overlay = Overlay::CopyFields;
    }

    pub(crate) fn open_filter_popover(&mut self) {
        self.commit_open_field();
        self.browsing.show_bounds_of_the_filter();
        self.overlay = Overlay::Filters;
    }

    pub(crate) fn toggle_copy_field(&mut self, field: FieldName) {
        self.settings.copy_fields.toggle(field);
        self.save_settings();
    }

    pub(crate) fn set_copy_fields(&mut self, fields: CopyFields) {
        self.settings.copy_fields = fields;
        self.save_settings();
    }

    pub(crate) fn open_dialog_over(&mut self, dialog: Overlay) {
        let opened_over = std::mem::replace(&mut self.overlay, dialog);
        if !matches!(opened_over, Overlay::None) {
            self.beneath.push(opened_over);
        }
    }

    pub(crate) fn close_the_top_dialog(&mut self) {
        let uncovered = self.beneath.pop().unwrap_or(Overlay::None);
        let closed = std::mem::replace(&mut self.overlay, uncovered);
        self.keep_what_outlives(closed);
    }

    pub(crate) fn close_every_dialog(&mut self) {
        let top = std::mem::take(&mut self.overlay);
        for closed in std::mem::take(&mut self.beneath).into_iter().chain([top]) {
            self.keep_what_outlives(closed);
        }
    }

    fn keep_what_outlives(&mut self, closed: Overlay) {
        match closed {
            Overlay::Settings(window) => self.uploads_ui.remember_a_closed_trust_review(&window),
            Overlay::TemplateEditor(editor) => self
                .metadata_tools
                .set_aside_an_unsaved_template_edit(editor),
            _ => {}
        }
    }

    fn find_in_the_stack<Window>(
        &self,
        window_of: fn(&Overlay) -> Option<&Window>,
    ) -> Option<&Window> {
        window_of(&self.overlay).or_else(|| self.beneath.iter().find_map(window_of))
    }

    fn find_in_the_stack_mut<Window>(
        &mut self,
        window_of: fn(&mut Overlay) -> Option<&mut Window>,
    ) -> Option<&mut Window> {
        window_of(&mut self.overlay).or_else(|| self.beneath.iter_mut().find_map(window_of))
    }

    pub(crate) fn close_overlay(&mut self) {
        if matches!(
            self.overlay,
            Overlay::ReleaseNotes | Overlay::ConfirmDiscard(_)
        ) {
            self.close_the_top_dialog();
            return;
        }
        if matches!(self.overlay, Overlay::CodeViewer(_)) {
            self.return_focus_from_code_viewer();
        }
        self.close_every_dialog();
    }

    pub(crate) fn is_recording_a_chord(&self) -> bool {
        matches!(&self.overlay, Overlay::Settings(window)
            if matches!(window.capture, Capture::Recording(_)))
    }

    pub(crate) fn start_recording(&mut self, action: Action) {
        self.set_capture(Capture::Recording(action));
    }

    pub(crate) fn cancel_recording(&mut self) {
        self.set_capture(Capture::Idle);
    }

    fn set_capture(&mut self, capture: Capture) {
        if let Some(window) = self.settings_window_mut() {
            window.capture = capture;
        }
    }

    fn capture(&self) -> Capture {
        self.settings_window()
            .map_or(Capture::Idle, |window| window.capture)
    }

    pub(crate) fn record_chord(&mut self, event: &KeyEvent, transaction: &Tx) {
        let Capture::Recording(action) = self.capture() else {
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
            Some(holder) => self.set_capture(Capture::Conflict {
                action,
                chord,
                holder,
            }),
            None => self.bind(action, chord),
        }
    }

    pub(crate) fn replace_conflicting_binding(&mut self) {
        if let Capture::Conflict { action, chord, .. } = self.capture() {
            self.bind(action, chord);
        }
    }
}
