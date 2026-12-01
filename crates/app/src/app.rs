use std::sync::Arc;

use rune::{App, AppSpec, Cx, El, Tx, Waker};

use crate::config_files::{self, ConfigFiles};
use crate::dispatch::dispatch_key;
use crate::error::AppError;
use crate::keys::Keys;
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::options::Options;
use crate::settings::{Settings, SettingsError};
use crate::state::{Folder, State};
use crate::{scenes, theme, view};

pub(crate) const WINDOW: (f32, f32) = (1440.0, 900.0);
const SYNTHETIC_FOLDER: &str = "2026-12-01 Match day";

pub(crate) fn build(options: &Options) -> Result<App<State>, AppError> {
    let items = load_items(options)?;
    let options = options.clone();
    let spec = AppSpec {
        setup: Some(connect_waker),
        poll: Some(apply_pending_events),
        scenes: scenes::SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new("Culling Experiment", WINDOW, state_is_built_by_init, render)
    };
    // Capture: a clicked cell takes focus and would otherwise swallow Return, Tab and arrows.
    Ok(App::new(spec)
        .init(move || initial_state(&options, &items))
        .on_key_capture(dispatch_key)
        .on_close(save_before_closing))
}

pub(crate) fn load_items(options: &Options) -> Result<Arc<[Item]>, AppError> {
    match &options.folder {
        Some(folder) => Ok(library::items_in_folder(&crate::state::canonical(folder))?.into()),
        None => Ok((0..options.synthetic_count).map(Item::Synthetic).collect()),
    }
}

fn initial_state(options: &Options, items: &Arc<[Item]>) -> State {
    // `headless_run` only answers from `init` on, and a one-frame `--snap` needs inline decode.
    let is_headless_run = rune::tooling::headless_run().is_some();
    let mut config = config_files_for(options, is_headless_run);
    let (settings, settings_problem) = load_settings(&mut config);
    let loader = Arc::new(Loader::new(items.clone(), is_headless_run));
    let mut state = State::new(items, loader, load_keys(&config), WINDOW.0);
    if let Some(file) = &config.sidebar_layout {
        state.use_sidebar_layout_file(file.clone());
    }
    state.config = config;
    state.settings = settings;
    state.loupe.prefetch = options.loupe_prefetch;
    open_initial_folder(&mut state, options);
    if let Some(problem) = settings_problem {
        state.report_problem("Settings error", &problem);
    }
    state
}

fn open_initial_folder(state: &mut State, options: &Options) {
    match &options.folder {
        Some(folder) => {
            state.folder = Folder::at(folder);
            state.remember_current_folder();
            state.read_metadata_from_files();
        }
        None => {
            state.folder = synthetic_folder();
            state.refresh_recent_folders();
            state.show_sample_content();
        }
    }
    state.apply_metadata_settings();
    state.refresh_order(&mut Tx::default());
    state.select(state.order.first().unwrap_or(0));
    state.show_current_photo_in_inspector();
    state.apply_loader_events(&mut Tx::default());
}

fn synthetic_folder() -> Folder {
    Folder {
        name: SYNTHETIC_FOLDER.into(),
        display_path: format!("~/Pictures/2026/{SYNTHETIC_FOLDER}"),
        path: None,
    }
}

fn config_files_for(options: &Options, is_headless_run: bool) -> ConfigFiles {
    let writable = options.config_directory.is_some() || !(is_headless_run || options.bench);
    let directory = options
        .config_directory
        .clone()
        .or_else(config_files::default_directory);
    let mut config = directory
        .map(|directory| ConfigFiles::in_directory(&directory, writable))
        .unwrap_or_default();
    config.writable = writable;
    if let Some(settings) = &options.settings {
        config.settings = Some(settings.clone());
    }
    if let Some(keymap) = &options.keymap {
        config.keymap = Some(keymap.clone());
    }
    if let Some(sidebar_layout) = &options.sidebar_layout {
        config.sidebar_layout = Some(sidebar_layout.clone());
    }
    config
}

// A file that does not parse is left alone: nothing is saved over it.
fn load_settings(config: &mut ConfigFiles) -> (Settings, Option<SettingsError>) {
    match config.load_settings() {
        Ok(settings) => (settings, None),
        Err(error) => {
            config.settings = None;
            (Settings::default(), Some(error))
        }
    }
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
    view::window(state, context.env().scale)
}

fn connect_waker(state: &mut State, waker: Waker) {
    state.loader.set_waker(waker.clone());
    state.connect_metadata_waker(waker.clone());
    state.waker = Some(waker);
}

fn save_before_closing(state: &mut State, _: &mut Tx) {
    state.save_before_closing();
}

fn apply_pending_events(state: &mut State, now: f64, transaction: &mut Tx) -> bool {
    let metadata_changed = state.apply_metadata_events(transaction);
    let toast_expired = state.expire_toast(now, transaction);
    state.apply_loader_events(transaction) || metadata_changed || toast_expired
}
