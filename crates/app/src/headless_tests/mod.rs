mod about;
mod background_file_operations;
mod batch_progress;
mod camera_crop;
mod camera_data;
mod caption_start;
mod capture_time;
mod chrome_layout;
mod code_viewer;
mod contrast_and_labels;
mod crop;
mod crop_tool;
mod culling;
mod deleting;
mod destinations;
mod diagnostics;
mod dialog_places;
mod discarding;
mod drag_out;
mod durable_uploads;
mod empty_library;
mod export_crop;
mod failed_saves;
mod field_menu;
mod filmstrip;
mod filmstrip_scrollbar;
mod filmstrip_scrolling;
mod filter_keys;
mod filters;
mod find_replace;
mod focus_peaking;
mod folder_nesting;
mod folder_paths;
mod folder_state;
mod folder_switcher;
mod folders;
#[path = "ftp_server.rs"]
mod ftp_server;
mod ftps_server;
mod full_screen;
mod grid_scrollbar;
mod header_fit;
mod held_photos;
mod hevc_pictures;
mod hidden_files;
mod info_rows;
mod ingest;
mod ingest_amounts;
mod keyword_suggestions;
mod long_folder_list;
mod memory;
mod metadata;
mod more_filters;
mod mouse_buttons;
mod multiple_folders;
mod name_truncation;
mod open_with_subfolders;
mod paging;
mod panel_scrollbars;
mod panels;
mod photo_menu;
mod picture_files;
mod preview_zoom;
mod problem_details;
mod raw_formats;
mod reading_progress;
mod refresh;
mod rejecting;
mod rename;
mod saved_filters;
mod saved_state;
mod saving_edits;
mod saving_metadata;
mod scaling;
mod selection;
mod sent_details;
mod settings;
mod settings_file;
mod settings_keys;
mod sidebar_marks;
mod small_previews;
mod sort;
mod spelling;
mod ssh_server;
mod startup;
mod steady_order;
mod switcher_limit;
mod template_editor;
mod undo_marks;
mod undo_shows_photos;
mod unplugged_folders;
mod unreadable;
mod updates;
mod upload;
mod upload_marks;
mod upload_spinner;
mod uploads_follow;
mod videos;
mod views;
mod zoom;
mod zoom_in_compare;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};
use tempfile::TempDir;

use crate::app::build;
use crate::facts::tests::jpeg_taken_with;
use crate::options::Options;
use crate::state::{State, UploadJobView, UploadPhase};

const SIZE: (f32, f32) = (1440.0, 900.0);
const SHORT_WINDOW: (f32, f32) = (1093.0, 614.0);
// why: file work on a busy CI runner can take many times longer than on a desktop
const LONGEST_WAIT: Duration = Duration::from_secs(60);

struct Harness {
    runtime: Runtime<State>,
    config: TempDir,
}

fn synthetic(image_count: u32) -> Harness {
    synthetic_with_config(image_count, tempfile::tempdir().unwrap())
}

fn synthetic_with_config(image_count: u32, config: TempDir) -> Harness {
    let options = Options {
        synthetic_count: image_count,
        ..Options::default()
    };
    launch_with_config(options, config)
}

fn launch(options: Options) -> Harness {
    let config = tempfile::tempdir().unwrap();
    launch_with_config(options, config)
}

fn launch_with_config(options: Options, config: TempDir) -> Harness {
    launch_in_a_window(options, config, SIZE)
}

fn launch_in_a_window(options: Options, config: TempDir, window: (f32, f32)) -> Harness {
    launch_in_a_window_at_scale(options, config, window, 1.0)
}

fn launch_in_a_window_at_scale(
    options: Options,
    config: TempDir,
    window: (f32, f32),
    scale: f32,
) -> Harness {
    memory::keep_freed_pictures_out_of_allocator_arenas();
    photorig_transfer::keychain::use_in_memory_store();
    let options = Options {
        config_directory: Some(config.path().to_owned()),
        ..options
    };
    let runtime = build(&options)
        .unwrap()
        .headless_runtime(window, Env::new(true, scale));
    let mut harness = Harness { runtime, config };
    harness.settle();
    harness
}

fn restart(mut app: Harness) -> Harness {
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    let mut reopened = launch_with_config(Options::default(), config);
    reopened.wait_until_the_folder_is_shown();
    reopened
}

fn photo_folder(photos: &[(&str, &str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, camera, capture_time) in photos {
        std::fs::write(
            folder.path().join(name),
            jpeg_taken_with(camera, capture_time, 1),
        )
        .unwrap();
    }
    folder
}

fn upload_job_view(job: u64, file_name: &str) -> UploadJobView {
    UploadJobView {
        job: photorig_transfer::JobId(job),
        file_name: file_name.into(),
        destination_name: "agency".into(),
        phase: UploadPhase::Sending,
        bytes_sent: 0,
        bytes_total: 1024,
        failure: None,
    }
}

fn deliver_upload_event(app: &mut Harness, event: photorig_transfer::UploadEvent) {
    app.runtime.update(move |state, _| {
        state
            .uploads
            .sink()
            .deliver(crate::upload::work::WorkNotice::Queue(event));
    });
    app.settle();
}

fn open(folder: &TempDir) -> Harness {
    let mut harness = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    harness.wait_for_the_capture_facts();
    harness
}

fn open_listed_folder(folder: &TempDir, photo_count: usize) -> Harness {
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.wait_until("the photos are listed", |state| {
        state.photos.image_count() == photo_count
    });
    app
}

fn index_of_named_photo(app: &Harness, name: &str) -> usize {
    (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"))
}

fn rect_of(app: &Harness, key: &str) -> [f32; 4] {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect
}

fn assert_inside_window(name: &str, rect: [f32; 4]) {
    let (width, height) = SHORT_WINDOW;
    let [x, y, w, h] = rect;
    assert!(
        x >= 0.0 && y >= 0.0 && x + w <= width + 0.5 && y + h <= height + 0.5,
        "{name} {x},{y} {w}×{h} is cut off by {width}×{height}"
    );
}

fn command() -> Mods {
    Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

fn alt_command() -> Mods {
    Mods {
        alt: true,
        ..command()
    }
}

fn shift_command() -> Mods {
    Mods {
        shift: true,
        ..command()
    }
}

fn shift() -> Mods {
    Mods {
        shift: true,
        ..Mods::default()
    }
}

pub(crate) fn attempts_until_given_up() -> impl Iterator<Item = ()> {
    let deadline = Instant::now() + LONGEST_WAIT;
    std::iter::from_fn(move || (Instant::now() < deadline).then_some(()))
}

impl Harness {
    fn state(&self) -> &State {
        &self.runtime.state
    }

    fn settle(&mut self) {
        self.run_three_frames();
        if self.state().overlay.settings_window().is_some() {
            self.state().wait_for_the_state_to_be_written();
            self.run_three_frames();
        }
        for () in attempts_until_given_up() {
            if !self.state().folder_listing.is_listing() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            self.run_three_frames();
        }
        panic!("timed out waiting for the folder to be listed");
    }

    fn run_three_frames(&mut self) {
        for _ in 0..3 {
            self.runtime.frame(1.0 / 60.0);
        }
    }

    fn wait_until(&mut self, awaited: &str, done: impl Fn(&State) -> bool) {
        for () in attempts_until_given_up() {
            self.settle();
            if done(&self.runtime.state) {
                self.runtime.frame(1.0 / 60.0);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("timed out waiting for {awaited}");
    }

    fn wait_for_the_capture_facts(&mut self) {
        self.wait_until("capture facts", |state| {
            state
                .photos
                .records()
                .iter()
                .all(|record| record.capture_time.is_some())
        });
    }

    fn wait_for_the_file_operation(&mut self) {
        self.wait_until("the file operation", |state| state.batch_jobs.is_idle());
    }

    fn wait_for_the_current_fields(&mut self) {
        self.wait_until("the fields of the current photo", |state| {
            state.current_fields().is_some()
        });
    }

    fn wait_for_the_decoded_thumbnails(&mut self) {
        self.wait_until("the decoded thumbnails", |state| {
            (0..state.photos.image_count())
                .filter(|&index| !state.photos.placeholders().is_withdrawn(index))
                .all(|index| state.thumbnails.decoded(index).is_some())
        });
    }

    fn wait_for_the_strip_pictures(&mut self) {
        for () in attempts_until_given_up() {
            self.settle();
            let layout = self.strip_frames();
            let state = &self.runtime.state;
            let every_picture_decoded = state.every_loupe_image_holds_what_it_asked_for()
                && layout
                    .iter()
                    .all(|(index, _)| state.thumbnails.decoded(*index).is_some());
            if every_picture_decoded && self.strip_window_settled(&layout) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("timed out waiting for the strip pictures");
    }

    fn strip_window_settled(&mut self, layout: &[(usize, [f32; 4])]) -> bool {
        self.settle();
        self.strip_frames() == *layout
    }

    fn strip_frames(&self) -> Vec<(usize, [f32; 4])> {
        let mut frames: Vec<(usize, [f32; 4])> = (self.runtime.elements().into_iter())
            .filter_map(|element| {
                let index = element.key?.strip_prefix('s')?.parse().ok()?;
                Some((index, element.rect))
            })
            .collect();
        frames.sort_by_key(|(index, _)| *index);
        frames
    }

    fn wait_for_the_shown_picture(&mut self) {
        self.wait_until(
            "the shown picture",
            State::current_photo_holds_what_it_asked_for,
        );
        self.runtime.update(|_, transaction| transaction.instant());
        self.settle();
    }

    fn key_with(&mut self, key: Key, mods: Mods) {
        self.runtime.key(KeyEvent { key, mods });
        self.settle();
    }

    fn press(&mut self, key: Key) {
        self.key_with(key, Mods::default());
    }

    fn type_text(&mut self, text: &str) {
        self.press(Key::Text(text.into()));
    }

    fn command_key(&mut self, character: char) {
        self.key_with(Key::Command(character), command());
    }

    fn position(&self, key: &str) -> (f32, f32) {
        self.runtime
            .find(key)
            .unwrap_or_else(|| panic!("no element {key:?}"))
    }

    fn labelled(&self, role: &str, label: &str) -> (f32, f32) {
        let element = self
            .runtime
            .elements()
            .into_iter()
            .find(|element| element.role == role && element.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no {role} labelled {label:?}"));
        let [x, y, width, height] = element.rect;
        (x + width / 2.0, y + height / 2.0)
    }

    fn choose_sort(&mut self, item: &str) {
        self.click("sort");
        self.click(item);
        self.press(rune::Key::Escape);
    }

    fn click_view(&mut self, name: &str) {
        self.click_at(self.labelled("radio", name));
    }

    fn click_at(&mut self, (x, y): (f32, f32)) {
        self.runtime.pointer_move(x, y);
        self.runtime.pointer_down(x, y);
        self.runtime.pointer_up(x, y);
        self.settle();
    }

    fn click(&mut self, key: &str) {
        self.click_at(self.position(key));
    }

    fn is_disabled(&self, key: &str) -> bool {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .is_some_and(|element| element.disabled)
    }

    fn middle_click(&mut self, key: &str) {
        let (x, y) = self.position(key);
        self.runtime.pointer_move(x, y);
        self.runtime.button_down(x, y, rune::PointerButton::Middle);
        self.runtime.button_up(x, y, rune::PointerButton::Middle);
        self.settle();
    }

    fn right_click(&mut self, key: &str) {
        let (x, y) = self.position(key);
        self.runtime.pointer_move(x, y);
        self.runtime
            .button_down(x, y, rune::PointerButton::Secondary);
        self.runtime.button_up(x, y, rune::PointerButton::Secondary);
        self.settle();
    }

    fn click_holding(&mut self, key: &str, mods: Mods) {
        self.runtime.physical_input(PhysicalInput::Modifiers(mods));
        self.click(key);
        self.runtime
            .physical_input(PhysicalInput::Modifiers(Mods::default()));
    }

    fn click_text(&mut self, wanted: &str) {
        let element = self
            .runtime
            .elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(wanted))
            .unwrap_or_else(|| panic!("no text {wanted:?}"));
        let [x, y, width, height] = element.rect;
        self.click_at((x + width / 2.0, y + height / 2.0));
    }

    fn photo_counts(&self) -> String {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("counts"))
            .and_then(|element| element.label)
            .expect("the footer counts the photos")
    }

    fn shows(&self, key: &str) -> bool {
        self.runtime.find(key).is_some()
    }

    fn shows_text(&self, wanted: &str) -> bool {
        self.runtime
            .elements()
            .iter()
            .any(|element| element.text.as_deref() == Some(wanted))
    }

    fn visible_names(&self) -> Vec<String> {
        let state = self.state();
        state
            .browsing
            .order()
            .visible()
            .iter()
            .map(|&index| state.photos.image_name(index))
            .collect()
    }

    fn selected(&self) -> Vec<usize> {
        self.state()
            .browsing
            .selection()
            .in_order(self.state().browsing.order())
    }

    fn config_file(&self, name: &str) -> PathBuf {
        self.config.path().join(name)
    }

    fn wait_for_the_settings_to_be_written(&self) {
        self.state().wait_for_the_settings_to_be_written();
    }

    fn saved_state(&self) -> crate::saved_state::SavedState {
        self.state().wait_for_the_state_to_be_written();
        crate::saved_state::saved_in(&self.config_file("state.sqlite"))
    }

    fn database(&self) -> photorig_state::StateDatabase {
        self.state().wait_for_the_state_to_be_written();
        let opened = photorig_state::open_or_start_over(&self.config_file("state.sqlite"));
        opened.unwrap().database
    }

    fn keep_destinations(&mut self, presets: Vec<photorig_transfer::DestinationPreset>) {
        self.database()
            .write::<photorig_state::StateError>(|writing| {
                (presets.iter()).try_for_each(|preset| writing.save_destination(preset, None))
            })
            .unwrap();
        self.runtime
            .update(|state, _| state.uploads_ui.stage_presets(presets));
    }

    fn queued_uploads(&self) -> Vec<crate::upload::queue_file::SavedJob> {
        let queued = self.saved_state().upload_queue.into_iter();
        queued.map(|(_, job)| job).collect()
    }

    fn saved_settings(&self) -> String {
        self.wait_for_the_settings_to_be_written();
        std::fs::read_to_string(self.config_file("settings.toml")).unwrap_or_default()
    }
}
