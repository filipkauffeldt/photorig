mod about;
mod actions;
mod arriving_photos;
mod background_file_operations;
mod background_opens;
mod batch_job_commands;
mod batch_jobs;
mod browsing;
mod caption_start;
mod capture_time_shift;
mod changed_while_away;
mod closing;
mod code_viewer;
mod compare;
mod connection_trust;
mod context_menu;
mod crop_paste;
#[cfg(test)]
mod crop_paste_tests;
mod crop_tool;
mod cropping;
mod default_upload;
mod detail_filters;
mod diagnostics;
mod dialog_places;
mod drag_out;
mod eject;
mod external;
mod file_commands;
mod file_history;
mod file_operation;
mod filmstrip;
mod filter;
mod find_replace;
mod folder;
mod folder_list;
mod folder_listing;
pub(crate) use context_menu::folders_removed_with_the_subfolders_of_the_menu_target;
pub(crate) use folder_list::FolderList;
#[cfg(test)]
pub(crate) use folder_list::REACH_CHECKS;
pub(crate) use folder_listing::FolderListing;
#[cfg(test)]
mod background_batches_tests;
#[cfg(test)]
mod background_opens_tests;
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
mod keyword_suggestions;
mod loupe;
mod mark_filter;
mod marking;
mod menus;
mod metadata_commands;
mod metadata_save_progress;
mod metadata_sources;
mod metadata_tools;
mod mouse_buttons;
mod name_samples;
mod notices;
mod overlay;
mod overlay_stack;
mod paging;
mod pane_details;
mod photo_holds;
mod photos;
mod photos_leaving;
mod picture_sources;
mod preferences;
mod problem_details;
#[cfg(test)]
mod reading_without_blocking_tests;
mod refresh;
mod resize_choice;
mod rotation;
mod running_scans;
mod saved_filters;
#[cfg(test)]
mod saves_while_switching_tests;
mod search;
mod second_half;
mod selection;
mod send_option_choices;
mod send_options_draft;
mod settings_keys;
mod settings_writer;
mod small_previews;
mod state_saving;
mod subfolder_scan;
mod template_editor;
mod template_picker;
mod toast;
mod undo;
mod unsaved_metadata;
mod update_status;
mod updates;
mod upload_commands;
pub(crate) mod uploads;
mod uploads_ui;
mod user_saves;
mod voice_memo;
mod watched_folders;
mod watermark_choice;
mod wheel_travel;
mod window;
mod zoom;

use std::sync::Arc;

use photorig_core::ImageId;
use rune::{Mods, Tx, Waker};

use crate::config_files::ConfigFiles;
use crate::ingest::IngestState;
use crate::keys::Keys;
use crate::library::Item;
use crate::loader::{Loader, LoaderEvent, ReadFacts, ThumbnailCache};
use crate::metadata::{EditedPhotos, MemoryStore};
use crate::saved_state::StateWriter;
use crate::settings::Settings;
use crate::sidebar_layout::SidebarLayout;
use crate::voice_memo::VoiceMemos;
use crate::work_gate::WorkGate;

use browsing::Travel;
pub(crate) use browsing::{
    Browsing, GridSection, Order, RangeInputs, Selection, ViewMode, compare_in_sort_order,
};
pub(crate) use menus::Menus;
use metadata_save_progress::SavingMetadata;
pub(crate) use notices::Notices;
pub(crate) use overlay_stack::OverlayStack;
pub(crate) use uploads_ui::UploadsUi;

pub(crate) use about::{LicenceListLine, PHOTORIG, ShownLicence, licence_list_lines};
#[cfg(test)]
pub(crate) use background_file_operations::FileOperationReport;
pub(crate) use background_file_operations::FileOperations;
use background_opens::BackgroundOpens;
pub(crate) use batch_jobs::{BatchJobHandle, BatchJobId, BatchJobView, BatchJobs, JobProgress};
use capture_time_shift::CaptureTimeShifts;
use changed_while_away::AwayCheck;
pub(crate) use code_viewer::{CodeStep, CodeViewer, code_cell_key, code_row_key};
pub(crate) use detail_filters::{DetailFilters, RangeBound};
pub(crate) use dialog_places::{DialogFolders, DialogPlace, titled};
use file_history::FileHistory;
pub(crate) use filmstrip::{FILMSTRIP, filmstrip_frame_key};
pub(crate) use filter::{Filter, PreparedFilter};
pub(crate) use find_replace::{FindOverview, FindPreview, FindReplace};
pub(crate) use folder::{
    Folder, canonical, library_is_empty, photo_count_of_every_folder, photo_count_of_row,
};
pub(crate) use folder_list::{
    ALL_FOLDERS_ROW, Crumb, FOLDER_LIST, FOLDER_SWITCHER, FolderRow, KEPT_FOLDER_VIEWS, Reach,
    SwitcherCard, SwitcherStep, folder_row_key, folders_above_the_open_folder, reach_of,
    switcher_card_key, switcher_card_removal_key,
};
pub(crate) use grid::{GridLayout, PointerPosition, cell_key};
pub(crate) use grid_lines::{GridLine, GridLines};
pub(crate) use header::{header_folds_its_filters, header_shortens_its_sort};
pub(crate) use histograms::Histograms;
pub(crate) use ingest_sheet::IngestPath;
pub(crate) use inspector::Inspector;
pub(crate) use loupe::Loupe;
pub(crate) use mark_filter::{
    Choice, FLAG_OPTIONS, FlagOption, LABEL_OPTIONS, LabelOption, MarkFilter, MarkOption, Picks,
    RATING_OPTIONS, Standing, StarBound, rating_position, unrejected_ratings,
};
pub(crate) use metadata_tools::{
    EditorStep, MetadataTools, TemplateChoice, TemplateEditor, TemplatePickerPurpose,
    TemplateSource, UnsavedAnswer,
};
pub(crate) use notices::{ProblemSource, Toast};
pub(crate) use overlay::{
    Capture, ConnectionTest, ExportDialog, Overlay, PresetDraft, RenameWindow, SettingsTab,
    SettingsWindow, ShiftWindow, SignInChoice, UploadDialog,
};
pub(crate) use paging::CursorMove;
use photo_holds::{HoldingWork, PhotoHolds};
use photos::unculled_record;
pub(crate) use photos::{Photos, Placeholder, Placeholders};
pub(crate) use picture_sources::PictureSources;
pub(crate) use refresh::Refresh;
pub(crate) use resize_choice::ResizeChoice;
pub(crate) use rotation::{QuarterTurns, Turn};
pub(crate) use saved_filters::SavedFilterEditor;
pub(crate) use selection::selected_photos;
pub(crate) use send_options_draft::{DraftSlot, SendOptionsDraft};
pub(crate) use settings_keys::{
    CLOSE_SETTINGS, SETTINGS_PAGE, SWITCHER_LIMIT_BOX, SWITCHER_LIMIT_SLIDER, typing_key,
};
use settings_writer::SettingsWriter;
#[cfg(test)]
pub(crate) use subfolder_scan::folders_with_photos_below;
pub(crate) use unsaved_metadata::DiscardQuestion;
pub(crate) use update_status::{
    RestartWait, UpdateAction, UpdatePlace, UpdateReading, UpdateStatus, read_update_status,
};
pub(crate) use updates::Updates;
pub(crate) use uploads::{
    CanceledPreparation, QueuedUpload, UploadJobView, UploadMark, UploadMarks, UploadPhase, Uploads,
};
pub(crate) use voice_memo::voice_memo_of_focused_photo;

pub(crate) use marking::{AutoAdvance, Mark};
pub(crate) use menus::FolderMenuTarget;
pub(crate) use pane_details::zoomed_detail_of;
pub(crate) use watermark_choice::{MarkKind, WatermarkChoice};
pub(crate) use wheel_travel::WheelTravel;
pub(crate) use window::WindowLayout;
use window::width_beside_the_panels;
pub(crate) use zoom::{ZoomStep, ZoomedDetail, ZoomedPicture};

pub(crate) struct State {
    pub(crate) folder: Folder,
    pub(crate) photos: Photos,
    pub(crate) browsing: Browsing,
    pub(crate) loupe: Loupe,
    pub(crate) window: WindowLayout,
    pub(crate) loader: Arc<Loader>,
    pub(crate) facts_gate: WorkGate,
    pub(crate) thumbnails: ThumbnailCache,
    pub(crate) keys: Keys,
    keymap_file_watch: keymap::KeymapFileWatch,
    pub(crate) settings: Settings,
    pub(crate) config: ConfigFiles,
    settings_writer: SettingsWriter,
    state_writer: StateWriter,
    pub(crate) dialog_folders: DialogFolders,
    pub(crate) wheel_travel: WheelTravel,
    pub(crate) overlay: OverlayStack,
    pub(crate) folder_list: FolderList,
    pub(crate) refresh: Refresh,
    pub(crate) folder_listing: FolderListing,
    pub(crate) away_check: AwayCheck,
    pub(crate) ingest: IngestState,
    pub(crate) batch_jobs: BatchJobs,
    pub(crate) capture_time_shifts: CaptureTimeShifts,
    pub(crate) file_operations: FileOperations,
    holds: PhotoHolds,
    pub(crate) voice_memos: VoiceMemos,
    pub(crate) waker: Option<Waker>,
    pub(crate) metadata: EditedPhotos,
    saving_metadata: SavingMetadata,
    background_opens: BackgroundOpens,
    pub(crate) cropping: crop_tool::Cropping,
    pub(crate) inspector: Inspector,
    pub(crate) metadata_tools: MetadataTools,
    pub(crate) notices: Notices,
    pub(crate) histograms: Histograms,
    pub(crate) uploads: Uploads,
    pub(crate) uploads_ui: UploadsUi,
    pub(crate) sidebar_layout: SidebarLayout,
    pub(crate) menus: Menus,
    pub(crate) file_history: FileHistory,
    pub(crate) updates: Updates,
}

impl State {
    pub(crate) fn new(items: &[Item], loader: Arc<Loader>, keys: Keys, window_width: f32) -> Self {
        let width_beside_panels = width_beside_the_panels(window_width);
        let mut state = Self {
            folder: Folder::default(),
            photos: Photos::listing(items),
            browsing: Browsing::new(width_beside_panels),
            loupe: Loupe::default(),
            window: WindowLayout::new(window_width),
            loader,
            facts_gate: WorkGate::default(),
            thumbnails: ThumbnailCache::default(),
            notices: Notices::new(keys.problems.clone()),
            keymap_file_watch: keymap::KeymapFileWatch::default(),
            keys,
            settings: Settings::default(),
            config: ConfigFiles::default(),
            settings_writer: SettingsWriter::new(),
            state_writer: StateWriter::default(),
            dialog_folders: DialogFolders::default(),
            wheel_travel: WheelTravel::default(),
            overlay: OverlayStack::default(),
            folder_list: FolderList::new(),
            refresh: Refresh::default(),
            folder_listing: FolderListing::new(),
            away_check: AwayCheck::default(),
            ingest: IngestState::default(),
            batch_jobs: BatchJobs::default(),
            capture_time_shifts: CaptureTimeShifts::default(),
            file_operations: FileOperations::default(),
            holds: PhotoHolds::default(),
            voice_memos: VoiceMemos::default(),
            waker: None,
            metadata: EditedPhotos::new(MemoryStore::default()),
            saving_metadata: SavingMetadata::default(),
            background_opens: BackgroundOpens::default(),
            cropping: crop_tool::Cropping::new(),
            inspector: Inspector::default(),
            metadata_tools: MetadataTools::new(),
            histograms: Histograms::default(),
            uploads: Uploads::new(),
            uploads_ui: UploadsUi::new(),
            sidebar_layout: SidebarLayout::default(),
            menus: Menus::new(),
            file_history: FileHistory::new(),
            updates: Updates::default(),
        };
        state.start_at_first_photo();
        state
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index < self.photos.image_count() {
            self.save_open_field_and_adopt(index, Selection::only(index));
        }
    }

    pub(crate) fn click(&mut self, index: usize, mods: Mods) {
        if self.photos.placeholders().contains(index) {
            return;
        }
        self.browsing.leave_the_cursor_to_the_user();
        if self.browsing.is_compare() {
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

    pub(crate) fn extend_selection_to(&mut self, index: usize) {
        let mut selection = self.browsing.selection().clone();
        selection.extend_to(index, self.browsing.order());
        self.save_open_field_and_adopt(index, selection);
    }

    fn toggle_selected(&mut self, index: usize) {
        let mut selection = self.browsing.selection().clone();
        selection.toggle(index);
        self.save_open_field_and_adopt(index, selection);
    }

    pub(crate) fn focus(&mut self, index: usize) {
        if index < self.photos.image_count() {
            self.save_open_field_and_adopt(index, self.browsing.selection().clone());
        }
    }

    pub(crate) fn move_cursor(&mut self, target: usize, transaction: &mut Tx) {
        match self.browsing.view_mode() {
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
        if self.browsing.view_mode() == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn open_single_view(&mut self) {
        if self.browsing.focused_index().is_none() {
            return;
        }
        self.browsing.show_single_view();
        self.keep_selection_around_the_cursor();
        self.load_loupe_window();
    }

    pub(crate) fn return_to_grid(&mut self, transaction: &mut Tx) {
        self.keep_open_crop();
        self.browsing.show_grid();
        self.keep_selection_around_the_cursor();
        self.release_loupe_window();
        transaction.scroll_to_instant("grid", 0.0, self.browsing.grid().scroll_offset());
        self.reveal_cursor_in_grid(transaction);
    }

    fn keep_selection_around_the_cursor(&mut self) {
        if !self.browsing.selection().contains(self.browsing.cursor()) {
            let cursor = self.browsing.cursor();
            self.save_open_field_and_adopt(cursor, Selection::only(cursor));
        }
    }

    pub(crate) fn refresh_order(&mut self, transaction: &mut Tx) {
        self.reorder(transaction);
        if self.browsing.view_mode() == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reorder(&mut self, transaction: &mut Tx) {
        self.metadata
            .keep_as_captionless(self.photo_being_worked_on());
        self.refresh_counts();
        let order = self.current_order();
        let reordering = self.browsing.show_in_order(order);
        self.save_open_field_and_adopt(reordering.cursor, reordering.selection);
        match self.browsing.view_mode() {
            ViewMode::Grid => self.forget_thumbnails_moved_out_of_view(&reordering.previous),
            ViewMode::Single { .. } => self.reload_or_leave_single_view(transaction),
            ViewMode::Compare { .. } => self.reload_or_leave_compare(transaction),
        }
    }

    // Leaving this photo out while one of its fields is in use would send the next keys to another.
    fn photo_being_worked_on(&self) -> Option<ImageId> {
        let in_use = self.inspector.is_in_use();
        let in_view = self.browsing.focused_index()?;
        let record = self.photos.record(in_view)?;
        in_use.then_some(record.id)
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
                    eprintln!("loupe {}: {reason}", self.photos.image_name(index));
                    a_photo_could_not_be_read = true;
                }
                LoaderEvent::UnreadableChanged
                | LoaderEvent::VideoRead
                | LoaderEvent::MarksMade => {
                    view_changed = true;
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
        let untouched = self.browsing.rests_untouched_on_the_first_photo();
        let place = (!self.browsing.shows_the_untouched_top())
            .then(|| self.place_to_keep_while_refreshing())
            .flatten();
        self.photos.record_capture_facts(facts);
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        if untouched && let Some(first) = self.browsing.order().first() {
            self.move_cursor(first, transaction);
        }
    }

    pub(crate) fn refresh_counts(&mut self) {
        self.photos.recount(
            self.browsing.filter(),
            &self.metadata,
            &self.uploads.marks,
            &self.settings.saved_filters,
            self.folder.is_several(),
        );
    }

    fn current_order(&self) -> Order {
        Order::of(
            self.photos.records(),
            self.photos.placeholders(),
            self.browsing.filter(),
            &self.metadata,
            &self.uploads.marks,
            self.settings.general.sorting(),
            &self.folder_ranks(),
        )
    }

    fn start_at_first_photo(&mut self) {
        self.refresh_counts();
        let order = self.current_order();
        self.browsing.start_at_the_first_photo_of(order);
    }

    fn reload_or_leave_single_view(&mut self, transaction: &mut Tx) {
        match self.browsing.order().is_empty() {
            true => self.return_to_grid(transaction),
            false => self.load_loupe_window(),
        }
    }

    fn reload_or_leave_compare(&mut self, transaction: &mut Tx) {
        self.browsing.drop_hidden_panes();
        if let Some(pane) = self.browsing.pane_to_focus() {
            self.focus(pane);
        }
        match self.browsing.compare_panes().is_empty() {
            true => self.return_to_grid(transaction),
            false => self.load_loupe_window(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_core::{Action, ImageRecord};
    use rune::PointerPress;

    use super::*;
    use crate::facts::synthetic_capture_facts;
    use crate::loader::tests::synthetic_items;
    use crate::metadata::Field;

    pub(crate) fn five_column_state(count: u32) -> State {
        let items = synthetic_items(count);
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.browsing.stage_grid_width(868.0);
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

        assert_eq!(state.browsing.cursor(), 1);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_a_photo_opened_in_single_view() {
        let mut state = five_column_state(3);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.browsing.cursor(), 0);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_the_photo_whose_field_took_focus() {
        let mut state = five_column_state(3);
        state.field_focus_changed(Field::Description, true);

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.browsing.cursor(), 0);
    }

    #[test]
    fn late_capture_times_leave_the_cursor_on_the_photo_whose_menu_is_open() {
        let mut state = five_column_state(3);
        state.open_photo_menu(0, PointerPress { x: 10.0, y: 10.0 }, &mut Tx::default());

        learn_that_the_first_photo_was_taken_last(&mut state);

        assert_eq!(state.browsing.cursor(), 0);
    }
}
