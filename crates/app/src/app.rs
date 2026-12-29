use std::sync::Arc;

use photorig_core::{Channel, channel};
use rune::{
    App, AppSpec, CloseResponse, Cx, El, QuitReason, QuitResponse, Tx, Waker, WindowPlacement,
};

use crate::config_files::{self, ConfigFiles};
use crate::dispatch::{dispatch_key, dispatch_modifier_key};
use crate::error::{AppError, describe};
use crate::keys::Keys;
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::local_first_run;
use crate::options::Options;
use crate::problem::Problem;
use crate::saved_state::{OldData, OldSettingsState, StateAtStart};
use crate::settings::{Settings, SettingsError};
use crate::state::{Folder, Overlay, State};
use crate::update_source::update_source_for_this_run;
use crate::voice_memo::Speaker;
use crate::{scenes, spelling, theme, view};

pub(crate) const WINDOW: (f32, f32) = (1440.0, 900.0);
const SYNTHETIC_FOLDER: &str = "2026-12-01 Match day";

pub(crate) fn build(options: &Options) -> Result<App<State>, AppError> {
    let items = items_before_any_folder_opens(options);
    let options = options.clone();
    let spec = AppSpec {
        setup: Some(connect_waker),
        poll: Some(apply_pending_events),
        scenes: scenes::SCENES,
        on_key: Some(dispatch_modifier_key),
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new(
            window_title(&options),
            WINDOW,
            state_is_built_by_init,
            render,
        )
    };
    // Capture: a clicked cell takes focus and would otherwise swallow Return, Tab and arrows.
    Ok(App::new(spec)
        .maximized(true)
        .init(move || initial_state(&options, &items))
        .on_placement(note_full_screen)
        .on_key_capture(dispatch_key)
        .on_field_menu(view::field_menu::show_field_menu)
        .on_popup_menu(view::field_menu::show_popup_menu)
        .modifier_keys()
        .on_close_request(ask_before_closing)
        .on_quit_request_with_reason(ask_before_quitting)
        .on_close(save_before_closing))
}

fn window_title(options: &Options) -> String {
    options.channel.window_title(channel::LOCAL_BRANCH)
}

fn items_before_any_folder_opens(options: &Options) -> Arc<[Item]> {
    match &options.folder {
        Some(_) => Vec::new().into(),
        None => (0..options.synthetic_count).map(Item::Synthetic).collect(),
    }
}

pub(crate) fn load_items(options: &Options) -> Result<Arc<[Item]>, AppError> {
    match &options.folder {
        Some(folder) => Ok(library::items_in_folder(&crate::state::canonical(folder))?
            .items
            .into()),
        None => Ok((0..options.synthetic_count).map(Item::Synthetic).collect()),
    }
}

fn initial_state(options: &Options, items: &Arc<[Item]>) -> State {
    // `headless_run` only answers from `init` on, and a one-frame `--snap` needs inline decode.
    let is_headless_run = rune::tooling::headless_run().is_some();
    let mut config = config_files_for(options, is_headless_run);
    let state_at_start = StateAtStart::open_for(&config);
    let (mut settings, old_settings, settings_problem) =
        load_settings_or_use_defaults(&mut config, state_at_start.is_still_to_import_settings());
    let mut restored = state_at_start.import_and_load(&config, old_settings);
    let queued_uploads = std::mem::take(&mut restored.saved.upload_queue);
    let watched_folders = std::mem::take(&mut restored.saved.watched_folders);
    if restored.has_taken_the_settings_state {
        settings.state_once_kept_here.clear();
    }
    spelling::hand_to_the_checker(&settings.general);
    let loader = Arc::new(Loader::new(items.clone(), is_headless_run));
    let mut state = State::new(items, loader, load_keys(&config), WINDOW.0);
    state.window.app_title = window_title(options);
    state.ingest.use_ledger(config.ingest_ledger.clone());
    state
        .ingest
        .use_timing_log_folder(config.ingest_log_folder());
    state.ingest.watches_volumes = options.watches_for_cards && !is_headless_run;
    state
        .uploads
        .use_trusted_host_keys(config.trusted_host_keys());
    state.config = config;
    state.note_the_keymap_file_as_seen();
    state.settings = settings;
    state.restore_the_saved_state(restored.saved, restored.writer);
    state.loupe.prefetch = options.loupe_prefetch;
    if is_headless_run {
        state.voice_memos.speaker = Speaker::Silent;
    }
    open_initial_folder(&mut state, options);
    for folder in &options.card_folders {
        state.add_card_folder(folder);
    }
    for problem in settings_problem.into_iter().chain(restored.problems) {
        state.notices.show_failure(problem);
    }
    state.announce_the_crash_from_the_last_run();
    state.restore_the_upload_queue(queued_uploads);
    if resumes_watched_folders(options, is_headless_run) {
        state.resume_watching(watched_folders);
    }
    state.begin_updates(update_source_for_this_run(
        options.channel,
        options.update_source.as_ref(),
        is_headless_run || options.bench,
    ));
    state
}

fn resumes_watched_folders(options: &Options, is_headless_run: bool) -> bool {
    let is_measured = options.bench || options.memory_scenario.is_some();
    !is_headless_run && !is_measured && options.synthetic_count == 0
}

fn open_initial_folder(state: &mut State, options: &Options) {
    let reopened_a_folder = match &options.folder {
        Some(folder) => {
            state.view_only(&crate::state::canonical(folder), &mut Tx::default());
            true
        }
        None if options.synthetic_count > 0 => {
            show_synthetic_folder(state);
            false
        }
        None => state.reopen_last_folder(&mut Tx::default()),
    };
    state.finish_listing_folders(&mut Tx::default());
    state.apply_metadata_settings();
    state.refresh_order(&mut Tx::default());
    if !reopened_a_folder {
        state.select(state.browsing.order().first().unwrap_or(0));
    }
    state.show_current_photo_in_inspector();
    state.apply_loader_events(&mut Tx::default());
}

fn show_synthetic_folder(state: &mut State) {
    state.folder = synthetic_folder();
    state.refresh_recent_folders();
    state.show_sample_content();
}

fn synthetic_folder() -> Folder {
    Folder {
        name: SYNTHETIC_FOLDER.into(),
        ..Folder::default()
    }
}

fn config_files_for(options: &Options, is_headless_run: bool) -> ConfigFiles {
    let writable = options.config_directory.is_some() || !(is_headless_run || options.bench);
    if writable && options.config_directory.is_none() && options.channel == Channel::Local {
        copy_from_dev_into_a_new_local_branch();
    }
    let directory = options
        .config_directory
        .clone()
        .or_else(config_files::default_directory);
    let mut config = directory
        .map(|directory| ConfigFiles::in_directory(&directory, writable))
        .unwrap_or_default();
    config.writable = writable;
    if options.config_directory.is_none() {
        config.ingest_ledger = photorig_ingest::default_ledger_path();
        config.state_database = photorig_state::default_path();
    }
    config.starts_over_from_a_newer_database = starts_over_from_a_newer_database(options);
    if let Some(settings) = &options.settings {
        config.settings = Some(settings.clone());
    }
    if let Some(keymap) = &options.keymap {
        config.keymap = Some(keymap.clone());
    }
    config
}

// Dev data may come from any branch. A folder the user chose, and the other channels', keep it.
fn starts_over_from_a_newer_database(options: &Options) -> bool {
    options.channel == Channel::Dev && options.config_directory.is_none()
}

fn copy_from_dev_into_a_new_local_branch() {
    if let (Some(config_root), Some(data_root)) = (dirs::config_dir(), dirs::data_dir()) {
        local_first_run::copy_from_dev_on_the_first_run(
            &config_root,
            &data_root,
            channel::LOCAL_BRANCH,
        );
    }
}

fn load_settings_or_use_defaults(
    config: &mut ConfigFiles,
    imports_old_state: bool,
) -> (Settings, OldData<OldSettingsState>, Option<Problem>) {
    let loaded = config.load_settings().and_then(|settings| {
        let old_settings = match imports_old_state {
            true => config.old_state_in(&settings)?,
            false => OldSettingsState::default(),
        };
        Ok((settings, old_settings))
    });
    let problem = match loaded {
        Ok((settings, old_settings)) => return (settings, OldData::Read(old_settings), None),
        Err(error @ SettingsError::Invalid { .. }) => {
            let detail = move_invalid_settings_aside(config, &error);
            settings_problem(&error, "is invalid", detail)
        }
        Err(error @ SettingsError::Unreadable { .. }) => {
            let detail = format!("{}. Changes will not be saved.", describe(&error));
            config.block_saving_settings(detail.clone());
            settings_problem(&error, "could not be read", detail)
        }
    };
    let old_settings = match config.settings_save_blocked_reason() {
        None => OldData::Read(OldSettingsState::default()),
        Some(_) => OldData::RetryNextStart,
    };
    (Settings::default(), old_settings, Some(problem))
}

fn move_invalid_settings_aside(config: &mut ConfigFiles, error: &SettingsError) -> String {
    match config.set_aside_damaged_settings() {
        Some(Ok(bad)) => format!(
            "{}. The file was kept as {}.",
            describe(error),
            photorig_core::path::display_path(&bad)
        ),
        Some(Err(failure)) => {
            let detail = format!(
                "{}. It could not be moved aside: {failure}",
                describe(error)
            );
            config.block_saving_settings(detail.clone());
            detail
        }
        None => describe(error),
    }
}

fn settings_problem(error: &SettingsError, summary_end: &str, detail: String) -> Problem {
    let path = match error {
        SettingsError::Invalid { path, .. } | SettingsError::Unreadable { path, .. } => path,
    };
    Problem::new(
        format!("{} {summary_end}", library::file_name(path)),
        detail,
    )
}

fn load_keys(config: &ConfigFiles) -> Keys {
    let keys = Keys::load(config.keymap.as_deref());
    for problem in &keys.problems {
        eprintln!("keymap: {problem}");
    }
    keys
}

fn state_is_built_by_init() -> State {
    unreachable!("App::init replaces AppSpec::init")
}

fn render(state: &State, context: &mut Cx<State>) -> El {
    context.help_look(theme::help_look());
    if matches!(state.overlay.top, Overlay::Settings(_)) {
        context.press_on_return();
    }
    view::window(state, context.env().scale)
}

fn connect_waker(state: &mut State, waker: Waker) {
    state.loader.set_waker(waker.clone());
    state.connect_metadata_waker(waker.clone());
    state.ingest.wake_through(waker.clone());
    state.batch_jobs.wake_through(waker.clone());
    state.capture_time_shifts.wake_through(waker.clone());
    state.file_operations.wake_through(waker.clone());
    state.voice_memos.wake_through(waker.clone());
    state.wake_settings_writes_through(waker.clone());
    state.wake_state_writes_through(waker.clone());
    state.uploads.connect_waker(waker.clone());
    state.folder_list.wake_through(waker.clone());
    state.refresh.wake_through(waker.clone());
    state.folder_listing.wake_through(waker.clone());
    state.away_check.wake_through(waker.clone());
    state.updates.wake_through(waker.clone());
    state.waker = Some(waker);
}

fn note_full_screen(state: &mut State, placement: WindowPlacement, _: &mut Tx) -> bool {
    state.window.note_window_placement(placement);
    state.check_invariants();
    false
}

fn ask_before_closing(state: &mut State, _: &mut Tx) -> CloseResponse {
    let response = state.ask_before_closing();
    state.check_invariants();
    response
}

fn ask_before_quitting(state: &mut State, reason: QuitReason, _: &mut Tx) -> QuitResponse {
    let response = match reason.is_session_end() {
        true => QuitResponse::Quit,
        false => state.ask_before_quitting(),
    };
    state.check_invariants();
    response
}

fn save_before_closing(state: &mut State, transaction: &mut Tx) {
    state.save_before_closing();
    state.apply_upload_events(transaction);
    state.uploads.save_the_queue_and_wait();
    state.check_invariants();
}

fn name_the_window_after_a_nested_folder(state: &State, transaction: &mut Tx) {
    match state.nested_name_of_the_open_folder() {
        Some(name) => transaction.set_title(format!("{name} - {}", state.window.app_title)),
        None => transaction.set_title(state.window.app_title.clone()),
    }
}

fn apply_pending_events(state: &mut State, now: f64, transaction: &mut Tx) -> bool {
    let loader_changed = state.apply_loader_events(transaction);
    let metadata_changed = state.apply_metadata_events(transaction);
    let view_restored = state.apply_pending_view_once_loaded(transaction);
    let uploads_changed = state.apply_upload_events(transaction);
    let settings_write_failed = state.apply_settings_write_failures();
    let state_write_reported = state.apply_state_write_reports();
    let ingest_changed = state.apply_ingest_messages(transaction);
    let capture_time_shifted = state.apply_capture_time_shift_events(transaction);
    let metadata_saves_shown = state.show_metadata_saves_when_slow(now, transaction);
    let batch_jobs_changed = state.apply_batch_job_events();
    let file_operations_changed = state.apply_file_operation_reports(transaction);
    let folders_changed = state.apply_found_subfolders(transaction);
    let folder_counts_arrived = state.folder_list.apply_arrived_folder_counts();
    let folder_listed = state.apply_folder_listings(transaction);
    let refresh_changed = state.apply_refresh_messages(transaction);
    let folders_came_or_went = state.apply_folder_presence_reports(transaction);
    let changes_found_while_away = state.apply_changes_found_while_away(transaction);
    let playback_failed = state.report_playback_failures();
    let updates_changed = state.apply_update_messages(transaction);
    let keymap_reloaded = state.reload_the_keymap_while_settings_are_open(now, transaction);
    let toast_expired = state.expire_toast(now, transaction);
    state.save_the_folder_views_when_due(now, transaction);
    state.check_folder_presence_when_due(now, transaction);
    state.reveal_the_open_folder_in_the_sidebar_once(transaction);
    name_the_window_after_a_nested_folder(state, transaction);
    let crops_sharpened = state.sharpen_the_crops_on_screen();
    let details_vanished = state.forget_vanished_problem_details();
    let changed = loader_changed
        || crops_sharpened
        || metadata_changed
        || view_restored
        || uploads_changed
        || settings_write_failed
        || state_write_reported
        || ingest_changed
        || capture_time_shifted
        || metadata_saves_shown
        || batch_jobs_changed
        || file_operations_changed
        || folders_changed
        || folder_counts_arrived
        || folder_listed
        || refresh_changed
        || folders_came_or_went
        || changes_found_while_away
        || playback_failed
        || updates_changed
        || keymap_reloaded
        || toast_expired
        || details_vanished;
    state.check_invariants();
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_ordinary_run_resumes_watched_folders() {
        let ordinary = Options::default();
        let bench = Options {
            bench: true,
            ..Options::default()
        };
        let memory_bench = Options {
            memory_scenario: Some("grid".into()),
            ..Options::default()
        };
        let made_up_photos = Options {
            synthetic_count: 5,
            ..Options::default()
        };

        assert!(resumes_watched_folders(&ordinary, false));
        assert!(!resumes_watched_folders(&ordinary, true));
        for options in [bench, memory_bench, made_up_photos] {
            assert!(!resumes_watched_folders(&options, false), "{options:?}");
        }
    }

    #[test]
    fn only_dev_starts_over_from_a_newer_database_and_only_in_its_own_folder() {
        let starts_over = |channel, config_directory: Option<&str>| {
            starts_over_from_a_newer_database(&Options {
                channel,
                config_directory: config_directory.map(Into::into),
                ..Options::default()
            })
        };

        assert!(starts_over(Channel::Dev, None));
        assert!(!starts_over(Channel::Dev, Some("chosen")));
        assert!(!starts_over(Channel::Local, None));
        assert!(!starts_over(Channel::Release, None));
    }
}
