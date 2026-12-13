mod about;
mod actions;
mod arriving_photos;
mod caption_start;
mod capture_time_shift;
mod changed_while_away;
mod closing;
mod code_viewer;
mod compare;
mod connection_trust;
mod context_menu;
mod counts;
mod default_upload;
mod diagnostics;
mod dialog_places;
mod drag_out;
mod eject;
mod external;
mod file_commands;
mod filter;
mod find_replace;
mod focus_point;
mod folder;
mod folder_counts;
mod folder_memory;
mod folder_nesting;
mod folder_opening;
mod folder_switcher;
mod full_screen;
mod grid;
mod grid_lines;
mod header;
mod histograms;
mod ingest_messages;
mod ingest_sheet;
mod inspector;
mod invariants;
mod keymap;
mod loupe;
mod mark_filter;
mod marking;
mod metadata_commands;
mod metadata_sources;
mod missing_folders;
mod mouse_buttons;
mod name_samples;
mod order;
mod overlay;
mod paging;
mod pane_details;
mod placeholders;
mod preferences;
mod problem_details;
mod refresh;
mod resize_choice;
mod rotation;
mod running_scans;
mod saved_filters;
mod saved_folder_views;
mod search;
mod selection;
mod send_option_choices;
mod send_options_draft;
mod session_readings;
mod settings_keys;
mod subfolder_scan;
mod template_editor;
mod template_picker;
mod toast;
mod undo;
mod update_status;
mod updates;
mod upload_commands;
mod upload_queue;
pub(crate) mod uploads;
mod voice_memo;
mod watermark_choice;
mod wheel_travel;
mod zoom;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use photorig_core::{CameraInfo, ImageId, ImageRecord, Orientation, Rating};
use photorig_meta::{Crop, MetadataTemplate};
use photorig_transfer::PresetFile;
use rune::{Mods, Tx, Waker};

use crate::config_files::ConfigFiles;
use crate::facts::synthetic_capture_facts;
use crate::folder_identity::ViewedFolders;
use crate::ingest::IngestState;
use crate::keys::Keys;
use crate::library::{self, Item};
use crate::loader::{FolderCovers, Loader, LoaderEvent, ReadFacts, ThumbnailCache};
use crate::metadata::{CodeTables, EditedPhotos, MarkScan, MemoryStore};
use crate::send::SendOptions;
use crate::settings::{PanelEdge, Settings};
use crate::shooting_info::ShootingInfo;
use crate::sidebar_layout::SidebarLayout;
use crate::theme::size;
use crate::voice_memo::VoiceMemos;
use crate::work_gate::WorkGate;

pub(crate) use about::{LicenceListLine, PHOTORIG, ShownLicence, licence_list_lines};
use changed_while_away::AwayCheck;
pub(crate) use code_viewer::{CodeStep, CodeViewer, code_cell_key};
pub(crate) use counts::LibraryCounts;
use diagnostics::ProblemHistory;
pub(crate) use dialog_places::{DialogPlace, titled};
pub(crate) use filter::Filter;
pub(crate) use find_replace::{FindOverview, FindPreview, FindReplace};
use folder::SidebarRowReveal;
pub(crate) use folder::{
    ALL_FOLDERS_ROW, FOLDER_LIST, Folder, FolderRow, Reach, canonical, folder_row_key, reach_of,
};
pub(crate) use folder_counts::FolderCounts;
use folder_memory::{FolderMemory, RememberedView};
pub(crate) use folder_nesting::{Crumb, Nesting};
pub(crate) use folder_opening::FolderOpening;
pub(crate) use folder_switcher::{
    FOLDER_SWITCHER, FolderSwitcher, SwitcherCard, SwitcherStep, switcher_card_key,
    switcher_card_removal_key,
};
pub(crate) use grid::{GridLayout, GridViewport, PointerPosition, grid_line_key};
pub(crate) use grid_lines::{GridLine, GridLines};
use histograms::{AwaitedHistogram, KeptHistogram};
pub(crate) use ingest_sheet::IngestPath;
pub(crate) use inspector::Inspector;
pub(crate) use loupe::Loupe;
pub(crate) use mark_filter::{
    CheckGroup, LABEL_OPTIONS, LabelOption, MOST_STARS, MarkFilter, STAR_OPTIONS, TAG_OPTIONS,
    TagOption,
};
pub(crate) use metadata_commands::CopiedMetadata;
use missing_folders::FolderPresenceChecks;
pub(crate) use order::{GridSection, Order, compare_in_sort_order};
pub(crate) use overlay::{
    Capture, ConnectionTest, ExportDialog, Overlay, PresetDraft, SettingsTab, SettingsWindow,
    UploadDialog,
};
pub(crate) use paging::CursorMove;
pub(crate) use placeholders::{Placeholder, Placeholders};
pub(crate) use problem_details::ProblemSource;
pub(crate) use refresh::Refresh;
pub(crate) use resize_choice::ResizeChoice;
pub(crate) use rotation::{QuarterTurns, Turn};
pub(crate) use saved_filters::SavedFilterEditor;
use saved_folder_views::SavingSchedule;
pub(crate) use search::Search;
pub(crate) use selection::Selection;
pub(crate) use send_options_draft::{DraftSlot, SendOptionsDraft};
use session_readings::SessionReadings;
pub(crate) use settings_keys::{
    CLOSE_SETTINGS, SETTINGS_PAGE, SWITCHER_LIMIT_BOX, SWITCHER_LIMIT_SLIDER, typing_key,
};
#[cfg(test)]
pub(crate) use subfolder_scan::folders_with_photos_below;
pub(crate) use template_editor::{EditorStep, TemplateEditor, UnsavedAnswer};
pub(crate) use template_picker::{TemplateChoice, TemplatePickerPurpose, TemplateSource};
pub(crate) use toast::Toast;
pub(crate) use update_status::{
    UpdateAction, UpdatePlace, UpdateReading, UpdateStatus, read_update_status,
};
pub(crate) use updates::Updates;
pub(crate) use uploads::{QueuedUpload, UploadJobView, UploadMark, UploadPhase, Uploads};

pub(crate) use capture_time_shift::CaptureTimeHistory;
pub(crate) use context_menu::{FolderMenu, FolderMenuTarget, RenameWindow, ShiftWindow};
pub(crate) use file_commands::FileUndoStep;
pub(crate) use marking::{AutoAdvance, Mark};
pub(crate) use watermark_choice::{MarkKind, WatermarkChoice};
pub(crate) use wheel_travel::WheelTravel;
pub(crate) use zoom::{Zoom, ZoomStep, ZoomedDetail, ZoomedPicture};

const SIDE_PANELS_WIDTH: f32 = size::SIDEBAR + size::INSPECTOR + 2.0 * size::INSET;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Grid,
    Single { zoomed: bool },
    Compare { zoomed: bool },
}

pub(crate) struct State {
    pub(crate) folder: Folder,
    pub(crate) shows_sample_content: bool,
    pub(crate) placeholders: Placeholders,
    pub(crate) records: Vec<ImageRecord>,
    pub(crate) counts: LibraryCounts,
    pub(crate) cursor: usize,
    cursor_follows_the_first_photo: bool,
    pub(crate) view_mode: ViewMode,
    pub(crate) grid: GridViewport,
    pub(crate) loupe: Loupe,
    pub(crate) stage_size: [f32; 2],
    header_width: f32,
    pub(crate) loader: Arc<Loader>,
    pub(crate) facts_gate: WorkGate,
    pub(crate) thumbnails: ThumbnailCache,
    pub(crate) keys: Keys,
    pub(crate) keymap_problems: Vec<String>,
    keymap_file_watch: keymap::KeymapFileWatch,
    pub(crate) settings: Settings,
    pub(crate) config: ConfigFiles,
    pub(crate) filter: Filter,
    pub(crate) order: Order,
    pub(crate) selection: Selection,
    pub(crate) compare_panes: Vec<usize>,
    pub(crate) orientations: HashMap<usize, Orientation>,
    pub(crate) crops: HashMap<ImageId, Crop>,
    pub(crate) wheel_travel: WheelTravel,
    pub(crate) search: Search,
    pub(crate) overlay: Overlay,
    pub(crate) settings_window: SettingsWindow,
    pub(crate) recent_folders: Vec<FolderRow>,
    folder_anchor: Option<PathBuf>,
    view_waiting_for_its_drive: Option<ViewedFolders>,
    pub(crate) folder_presence: FolderPresenceChecks,
    pub(crate) folder_switcher: FolderSwitcher,
    pub(crate) folder_opening: FolderOpening,
    pub(crate) folder_counts: FolderCounts,
    open_folder_row_reveal: SidebarRowReveal,
    folder_covers: FolderCovers,
    folder_memory: FolderMemory,
    saving_folder_views: SavingSchedule,
    pub(crate) refresh: Refresh,
    pub(crate) away_check: AwayCheck,
    session_readings: SessionReadings,
    pending_view: Option<RememberedView>,
    facts_awaited: usize,
    marks_loaded: bool,
    pub(crate) ingest: IngestState,
    pub(crate) voice_memos: VoiceMemos,
    pub(crate) waker: Option<Waker>,
    pub(crate) metadata: EditedPhotos,
    pub(crate) inspector: Inspector,
    pub(crate) codes: CodeTables,
    pub(crate) copied_metadata: Option<CopiedMetadata>,
    pub(crate) template_choices: Vec<TemplateChoice>,
    pub(crate) template_picker_purpose: TemplatePickerPurpose,
    pub(crate) template_editor: TemplateEditor,
    pub(crate) template_menu: Option<(f32, f32)>,
    pub(crate) toast: Option<Toast>,
    problem_history: ProblemHistory,
    pub(crate) window_size: [f32; 2],
    pub(crate) full_screen: bool,
    pub(crate) display_scale: f32,
    pub(crate) problem_details: Option<ProblemSource>,
    counts_stale: bool,
    template: Option<MetadataTemplate>,
    mark_scan: Option<MarkScan>,
    pub(crate) shooting_info: HashMap<ImageId, ShootingInfo>,
    histograms: HashMap<ImageId, KeptHistogram>,
    histogram_awaited: Option<AwaitedHistogram>,
    pub(crate) uploads: Uploads,
    pub(crate) uploads_panel_open: bool,
    pub(crate) upload_presets: PresetFile,
    pub(crate) upload_dialog: UploadDialog,
    pub(crate) export_dialog: ExportDialog,
    pub(crate) sidebar_layout: SidebarLayout,
    sidebar_layout_file: Option<PathBuf>,
    pub(crate) photo_menu: Option<(f32, f32)>,
    pub(crate) folder_menu: Option<FolderMenu>,
    pub(crate) sort_menu_open: bool,
    pub(crate) rename_window: RenameWindow,
    pub(crate) shift_window: ShiftWindow,
    pub(crate) find_replace: FindReplace,
    pub(crate) code_viewer: CodeViewer,
    pub(crate) file_undo: Vec<FileUndoStep>,
    pub(crate) capture_time_history: CaptureTimeHistory,
    pub(crate) trash: crate::file_ops::TrashFiles,
    pub(crate) updates: Updates,
}

impl State {
    pub(crate) fn new(items: &[Item], loader: Arc<Loader>, keys: Keys, window_width: f32) -> Self {
        let width_beside_panels = window_width - SIDE_PANELS_WIDTH;
        let mut state = Self {
            folder: Folder::default(),
            shows_sample_content: false,
            placeholders: Placeholders::default(),
            records: unculled_records(items),
            counts: LibraryCounts::default(),
            cursor: 0,
            cursor_follows_the_first_photo: true,
            view_mode: ViewMode::Grid,
            grid: GridViewport::new(width_beside_panels),
            loupe: Loupe::default(),
            stage_size: [width_beside_panels, 600.0],
            header_width: window_width - size::SIDEBAR - size::INSET,
            loader,
            facts_gate: WorkGate::default(),
            thumbnails: ThumbnailCache::default(),
            keymap_problems: keys.problems.clone(),
            keymap_file_watch: keymap::KeymapFileWatch::default(),
            keys,
            settings: Settings::default(),
            config: ConfigFiles::default(),
            filter: Filter::default(),
            order: Order::default(),
            selection: Selection::default(),
            compare_panes: Vec::new(),
            orientations: HashMap::new(),
            crops: HashMap::new(),
            wheel_travel: WheelTravel::default(),
            search: Search::default(),
            overlay: Overlay::default(),
            settings_window: SettingsWindow::default(),
            recent_folders: Vec::new(),
            folder_anchor: None,
            view_waiting_for_its_drive: None,
            folder_presence: FolderPresenceChecks::default(),
            folder_switcher: FolderSwitcher::default(),
            folder_opening: FolderOpening::default(),
            folder_counts: FolderCounts::default(),
            open_folder_row_reveal: SidebarRowReveal::Done,
            folder_covers: FolderCovers::default(),
            folder_memory: FolderMemory::default(),
            saving_folder_views: SavingSchedule::default(),
            refresh: Refresh::default(),
            away_check: AwayCheck::default(),
            session_readings: SessionReadings::default(),
            pending_view: None,
            facts_awaited: 0,
            marks_loaded: true,
            ingest: IngestState::default(),
            voice_memos: VoiceMemos::default(),
            waker: None,
            metadata: EditedPhotos::new(MemoryStore::default()),
            inspector: Inspector::default(),
            codes: CodeTables::default(),
            copied_metadata: None,
            template_choices: Vec::new(),
            template_picker_purpose: TemplatePickerPurpose::default(),
            template_editor: TemplateEditor::default(),
            template_menu: None,
            toast: None,
            problem_history: ProblemHistory::default(),
            window_size: [window_width, 0.0],
            full_screen: false,
            display_scale: 1.0,
            problem_details: None,
            counts_stale: false,
            template: None,
            mark_scan: None,
            shooting_info: HashMap::new(),
            histograms: HashMap::new(),
            histogram_awaited: None,
            uploads: Uploads::new(),
            uploads_panel_open: false,
            upload_presets: PresetFile::default(),
            upload_dialog: UploadDialog::remembered(None, &SendOptions::default()),
            export_dialog: ExportDialog::default(),
            sidebar_layout: SidebarLayout::default(),
            sidebar_layout_file: None,
            photo_menu: None,
            folder_menu: None,
            sort_menu_open: false,
            rename_window: RenameWindow::default(),
            shift_window: ShiftWindow::default(),
            find_replace: FindReplace::default(),
            code_viewer: CodeViewer::default(),
            file_undo: Vec::new(),
            capture_time_history: CaptureTimeHistory::default(),
            trash: crate::file_ops::trash_files,
            updates: Updates::default(),
        };
        state.start_at_first_photo();
        state
    }

    pub(crate) fn image_count(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn image_name(&self, index: usize) -> String {
        self.records
            .get(index)
            .map(|record| library::file_name(&record.path))
            .unwrap_or_default()
    }

    pub(crate) fn photo_count(&self) -> usize {
        self.image_count() - self.placeholders.withdrawn_count()
    }

    pub(crate) fn has_photos(&self) -> bool {
        self.photo_count() > 0
    }

    pub(crate) fn is_single_view(&self) -> bool {
        matches!(self.view_mode, ViewMode::Single { .. })
    }

    pub(crate) fn is_compare(&self) -> bool {
        matches!(self.view_mode, ViewMode::Compare { .. })
    }

    pub(crate) fn focused_index(&self) -> Option<usize> {
        self.order.contains(self.cursor).then_some(self.cursor)
    }

    pub(crate) fn turns_of(&self, index: usize) -> QuarterTurns {
        let wanted = self.orientations.get(&index);
        let stored = self.records.get(index).map(|record| record.orientation);
        match (stored, wanted) {
            (Some(stored), Some(&wanted)) => {
                rotation::turns_from(stored, wanted).unwrap_or_default()
            }
            _ => QuarterTurns::default(),
        }
    }

    pub(crate) fn orientation_of(&self, index: usize) -> Orientation {
        let stored = self.records.get(index).map(|record| record.orientation);
        let wanted = self.orientations.get(&index).copied();
        wanted.or(stored).unwrap_or_default()
    }

    pub(crate) fn grid_width_beside_panels(&self) -> f32 {
        let panels = self.settings.panels;
        let mut width = self.grid.width;
        if !panels.sidebar {
            width -= self.panel_length(PanelEdge::Sidebar) - size::INSET;
        }
        if !panels.metadata {
            width -= self.panel_length(PanelEdge::Metadata) + size::HANDLE;
        }
        width
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index < self.image_count() {
            self.save_open_field_and_adopt(index, Selection::only(index));
        }
    }

    pub(crate) fn click(&mut self, index: usize, mods: Mods) {
        if self.placeholders.contains(index) {
            return;
        }
        self.leave_the_cursor_to_the_user();
        if self.is_compare() {
            self.focus(index);
            return;
        }
        if mods.shift {
            self.extend_selection_to(index);
        } else if mods.cmd {
            self.toggle_selected(index);
        } else {
            self.select(index);
        }
    }

    pub(crate) fn leave_the_cursor_to_the_user(&mut self) {
        self.cursor_follows_the_first_photo = false;
        self.ingest.follows_arrivals = false;
    }

    pub(crate) fn extend_selection_to(&mut self, index: usize) {
        let mut selection = self.selection.clone();
        selection.extend_to(index, &self.order);
        self.save_open_field_and_adopt(index, selection);
    }

    fn toggle_selected(&mut self, index: usize) {
        let mut selection = self.selection.clone();
        selection.toggle(index);
        self.save_open_field_and_adopt(index, selection);
    }

    pub(crate) fn focus(&mut self, index: usize) {
        if index < self.image_count() {
            self.save_open_field_and_adopt(index, self.selection.clone());
        }
    }

    pub(crate) fn move_cursor(&mut self, target: usize, transaction: &mut Tx) {
        match self.view_mode {
            ViewMode::Compare { .. } => self.focus(target),
            ViewMode::Single { .. } => self.select(target),
            ViewMode::Grid => {
                self.select(target);
                self.reveal_cursor_in_grid(transaction);
            }
        }
    }

    pub(crate) fn extend_cursor(&mut self, target: usize, transaction: &mut Tx) {
        self.extend_selection_to(target);
        if self.view_mode == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn open_single_view(&mut self) {
        if self.focused_index().is_none() {
            return;
        }
        self.view_mode = ViewMode::Single { zoomed: false };
        self.keep_selection_around_the_cursor();
        self.load_loupe_window();
    }

    pub(crate) fn return_to_grid(&mut self, transaction: &mut Tx) {
        self.view_mode = ViewMode::Grid;
        self.keep_selection_around_the_cursor();
        self.release_loupe_window();
        transaction.scroll_to_instant("grid", 0.0, self.grid.scroll_offset.get());
        self.reveal_cursor_in_grid(transaction);
    }

    fn keep_selection_around_the_cursor(&mut self) {
        if !self.selection.contains(self.cursor) {
            let cursor = self.cursor;
            self.save_open_field_and_adopt(cursor, Selection::only(cursor));
        }
    }

    pub(crate) fn refresh_order(&mut self, transaction: &mut Tx) {
        self.reorder(transaction);
        if self.view_mode == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reorder(&mut self, transaction: &mut Tx) {
        let previous = std::mem::take(&mut self.order);
        self.refresh_counts();
        self.order = self.current_order();
        self.keep_cursor_visible(&previous);
        match self.view_mode {
            ViewMode::Grid => self.forget_thumbnails_moved_out_of_view(&previous),
            ViewMode::Single { .. } => self.reload_or_leave_single_view(transaction),
            ViewMode::Compare { .. } => self.reload_or_leave_compare(transaction),
        }
    }

    pub(crate) fn apply_loader_events(&mut self, transaction: &mut Tx) -> bool {
        let mut view_changed = false;
        let mut a_photo_could_not_be_read = false;
        let mut a_picture_arrived = false;
        for event in self.loader.take_events() {
            match event {
                LoaderEvent::DetailDecoded {
                    index,
                    full_size,
                    bounds,
                } => {
                    view_changed |= self.record_detail(index, full_size, bounds);
                    a_picture_arrived = true;
                }
                LoaderEvent::Failed { index, reason } => {
                    eprintln!("loupe {}: {reason}", self.image_name(index));
                    a_photo_could_not_be_read = true;
                }
                LoaderEvent::FactsRead(facts) => {
                    self.record_capture_facts(facts, transaction);
                    view_changed = true;
                }
                LoaderEvent::PictureShapeChanged => {
                    view_changed = true;
                    a_picture_arrived = true;
                }
                LoaderEvent::HistogramComputed {
                    index,
                    histogram,
                    kind,
                } => {
                    self.keep_histogram(index, histogram, kind);
                    view_changed = true;
                }
            }
        }
        if a_photo_could_not_be_read {
            self.check_the_listed_folders(transaction);
        }
        if a_picture_arrived {
            self.want_histogram_of_cursor();
        }
        view_changed
    }

    fn record_capture_facts(&mut self, facts: Vec<ReadFacts>, transaction: &mut Tx) {
        self.facts_awaited = self.facts_awaited.saturating_sub(facts.len());
        let untouched = self.cursor_follows_the_first_photo
            && self.order.first() == Some(self.cursor)
            && self.selection.len() <= 1;
        for read in facts {
            if let Some(record) = self.records.get_mut(read.index) {
                read.facts.apply_to(record);
                record.file_size = read.file_size;
            }
        }
        self.reorder(transaction);
        if untouched && let Some(first) = self.order.first() {
            self.move_cursor(first, transaction);
        }
    }

    fn current_order(&self) -> Order {
        Order::of(
            &self.records,
            &self.placeholders,
            &self.filter,
            &self.metadata,
            &self.uploads,
            self.settings.general.sort,
            &self.folder_ranks(),
        )
    }

    fn start_at_first_photo(&mut self) {
        self.cursor_follows_the_first_photo = true;
        self.refresh_counts();
        self.order = self.current_order();
        self.cursor = self.order.first().unwrap_or(0);
        self.selection = match self.order.first() {
            Some(first) => Selection::only(first),
            None => Selection::default(),
        };
    }

    fn keep_cursor_visible(&mut self, previous: &Order) {
        let mut selection = self.selection.clone();
        selection.retain_visible(&self.order);
        if self.order.contains(self.cursor) {
            let came_back_into_view = !previous.contains(self.cursor);
            if came_back_into_view && selection.is_empty() {
                selection = Selection::only(self.cursor);
            }
            self.save_open_field_and_adopt(self.cursor, selection);
            return;
        }
        let Some(survivor) = self.order.nearest_survivor(previous, self.cursor) else {
            self.save_open_field_and_adopt(self.cursor, selection);
            return;
        };
        if selection.is_empty() {
            selection = Selection::only(survivor);
        }
        self.save_open_field_and_adopt(survivor, selection);
    }

    fn reload_or_leave_single_view(&mut self, transaction: &mut Tx) {
        match self.order.is_empty() {
            true => self.return_to_grid(transaction),
            false => self.load_loupe_window(),
        }
    }

    fn reload_or_leave_compare(&mut self, transaction: &mut Tx) {
        self.drop_hidden_panes();
        match self.compare_panes.is_empty() {
            true => self.return_to_grid(transaction),
            false => self.load_loupe_window(),
        }
    }
}

fn unculled_records(items: &[Item]) -> Vec<ImageRecord> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| unculled_record(index, item))
        .collect()
}

fn unculled_record(index: usize, item: &Item) -> ImageRecord {
    let mut record = ImageRecord {
        id: ImageId(index as u64),
        path: item.path(),
        companion: item.companion(),
        voice_memo: item.voice_memo(),
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Normal,
        file_size: 0,
        tagged: false,
        rating: Rating(0),
        label: None,
        shooting: Default::default(),
    };
    if let Item::Synthetic(number) = item {
        synthetic_capture_facts(*number).apply_to(&mut record);
    }
    record
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_core::Action;
    use rune::PointerPress;

    use super::*;
    use crate::loader::tests::synthetic_items;
    use crate::metadata::Field;

    pub(crate) fn five_column_state(count: u32) -> State {
        let items = synthetic_items(count);
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.grid.width = 868.0;
        state
    }

    pub(crate) fn record_named(name: &str) -> ImageRecord {
        unculled_record(
            0,
            &Item::File {
                path: name.into(),
                companion: None,
                voice_memo: None,
            },
        )
    }

    fn learn_that_the_first_photo_was_taken_last(state: &mut State) {
        let read = ReadFacts {
            index: 0,
            facts: synthetic_capture_facts(100),
            file_size: 0,
        };
        state.record_capture_facts(vec![read], &mut Tx::default());
    }

    #[test]
    fn late_capture_times_take_an_untouched_cursor_to_the_new_first_photo() {
        let mut state = five_column_state(3);

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.cursor, 1);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_a_photo_opened_in_single_view() {
        let mut state = five_column_state(3);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_the_photo_whose_field_took_focus() {
        let mut state = five_column_state(3);
        state.field_focus_changed(Field::Description, true);

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_the_photo_whose_menu_is_open() {
        let mut state = five_column_state(3);
        state.open_photo_menu(0, PointerPress { x: 10.0, y: 10.0 }, &mut Tx::default());

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.cursor, 0);
    }
}
