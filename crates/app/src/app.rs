use std::path::Path;
use std::sync::Arc;

use rune::{App, AppSpec, Cx, El, KeyEvent, Tx, Waker};

use crate::error::AppError;
use crate::keys::{self, Keys};
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::options::Options;
use crate::state::{Folder, State};
use crate::{sample, scenes, settings, sidebar_layout, theme, view};

pub(crate) const WINDOW: (f32, f32) = (1440.0, 900.0);

pub(crate) fn build(options: &Options) -> Result<App<State>, AppError> {
    let items = load_items(options)?;
    let keys = load_keys(options);
    let folder = describe_folder(options);
    let shows_sample_content = options.folder.is_none();
    let sidebar_layout_file = options
        .sidebar_layout
        .clone()
        .or_else(sidebar_layout::default_path);
    let loupe_prefetch = options.loupe_prefetch;
    let settings_file = options.settings.clone().or_else(settings::default_path);
    let spec = AppSpec {
        setup: Some(connect_waker),
        poll: Some(apply_pending_events),
        scenes: scenes::SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new("Culling Experiment", WINDOW, state_is_built_by_init, render)
    };
    let initial_state = move || {
        // `headless_run` only answers from `init` on, and a one-frame `--snap` needs inline decode.
        let decode_inline = rune::tooling::headless_run().is_some();
        let loader = Arc::new(Loader::new(items.clone(), decode_inline));
        let mut state = State::new(&items, loader, keys, WINDOW.0);
        state.folder = folder;
        if let Some(file) = &sidebar_layout_file {
            state.use_sidebar_layout_file(file.clone());
        }
        match shows_sample_content {
            true => state.show_sample_content(),
            false => state.read_metadata_from_files(),
        }
        apply_settings(&mut state, settings_file.as_deref());
        state.show_current_photo_in_inspector();
        state.loupe.prefetch = loupe_prefetch;
        state
    };
    // Capture: a clicked cell takes focus and would otherwise swallow Return, Tab and arrows.
    Ok(App::new(spec)
        .init(initial_state)
        .on_key_capture(dispatch_key)
        .on_close(save_before_closing))
}

pub(crate) fn load_items(options: &Options) -> Result<Arc<[Item]>, AppError> {
    match &options.folder {
        Some(folder) => Ok(library::items_in_folder(folder)?.into()),
        None => Ok((0..options.synthetic_count).map(Item::Synthetic).collect()),
    }
}

fn load_keys(options: &Options) -> Keys {
    let path = options.keymap.clone().or_else(keys::default_path);
    let keys = Keys::load(path.as_deref());
    for problem in &keys.problems {
        eprintln!("keymap: {problem}");
    }
    keys
}

fn describe_folder(options: &Options) -> Folder {
    let Some(folder) = &options.folder else {
        let (name, _) = sample::FOLDERS[0];
        return Folder {
            name: name.into(),
            display_path: format!("~/Pictures/2026/{name}"),
        };
    };
    let absolute = folder.canonicalize().unwrap_or_else(|_| folder.clone());
    let path_below_home = dirs::home_dir().and_then(|home| {
        absolute
            .strip_prefix(home)
            .ok()
            .map(|below| below.to_owned())
    });
    Folder {
        name: library::file_name(&absolute),
        display_path: match path_below_home {
            Some(below) => format!("~/{}", below.display()),
            None => absolute.display().to_string(),
        },
    }
}

fn state_is_built_by_init() -> State {
    unreachable!("App::init replaces AppSpec::init")
}

fn render(state: &State, context: &mut Cx<State>) -> El {
    view::window(state, context.env().scale)
}

fn connect_waker(state: &mut State, waker: Waker) {
    state.loader.set_waker(waker.clone());
    state.connect_metadata_waker(waker);
}

fn save_before_closing(state: &mut State, _: &mut Tx) {
    state.save_before_closing();
}

fn apply_settings(state: &mut State, settings_file: Option<&Path>) {
    let Some(settings_file) = settings_file else {
        return;
    };
    match settings::load(settings_file) {
        Ok(settings) => state.use_settings(settings),
        Err(error) => state.report_problem("Settings error", &error),
    }
}

fn apply_pending_events(state: &mut State, now: f64, transaction: &mut Tx) -> bool {
    let metadata_changed = state.apply_metadata_events();
    let toast_expired = state.expire_toast(now, transaction);
    state.apply_loader_events(transaction) || metadata_changed || toast_expired
}

fn dispatch_key(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let Some(action) = state.keys.action(event, transaction) else {
        return false;
    };
    if transaction.text_focused() && keys::belongs_to_a_text_field(event, action) {
        return false;
    }
    transaction.instant();
    state.apply(action, transaction)
}

#[cfg(test)]
mod tests {
    use cull_core::Rating;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::*;
    use crate::state::ViewMode;

    const SIZE: (f32, f32) = (1440.0, 900.0);

    fn runtime(image_count: u32) -> Runtime<State> {
        let options = Options {
            synthetic_count: image_count,
            keymap: Some("no-such-keymap.toml".into()),
            ..Options::default()
        };
        let mut runtime = build(&options)
            .unwrap()
            .headless_runtime(SIZE, Env::new(true, 1.0));
        settle(&mut runtime);
        runtime
    }

    fn settle(runtime: &mut Runtime<State>) {
        for _ in 0..3 {
            runtime.frame(1.0 / 60.0);
        }
    }

    fn press(runtime: &mut Runtime<State>, key: Key) {
        runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        settle(runtime);
    }

    fn type_text(runtime: &mut Runtime<State>, text: &str) {
        press(runtime, Key::Text(text.into()));
    }

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        settle(runtime);
    }

    fn is_on_screen(runtime: &Runtime<State>, key: &str) -> bool {
        runtime
            .find(key)
            .is_some_and(|(_, y)| (0.0..SIZE.1).contains(&y))
    }

    #[test]
    fn keys_move_cull_and_open_the_single_view() {
        let mut runtime = runtime(200);

        press(&mut runtime, Key::Right);
        type_text(&mut runtime, "t");
        type_text(&mut runtime, "3");
        press(&mut runtime, Key::Enter);
        type_text(&mut runtime, "z");

        assert_eq!(runtime.state.view_mode, ViewMode::Single { zoomed: true });
        let record = &runtime.state.records[1];
        assert_eq!((record.tagged, record.rating), (true, Rating(3)));
        press(&mut runtime, Key::Escape);
        assert_eq!(runtime.state.view_mode, ViewMode::Grid);
    }

    #[test]
    fn the_grid_follows_the_cursor_and_returns_to_it_from_the_single_view() {
        let mut runtime = runtime(10_000);

        press(&mut runtime, Key::End);
        assert!(is_on_screen(&runtime, "c9999"));
        press(&mut runtime, Key::Enter);
        press(&mut runtime, Key::Left);
        press(&mut runtime, Key::Escape);

        assert!(is_on_screen(&runtime, "c9998"));
    }

    #[test]
    fn a_trip_to_the_single_view_leaves_the_grid_where_it_was() {
        let mut runtime = runtime(1_000);
        runtime.wheel_xy(SIZE.0 / 2.0, SIZE.1 / 2.0, 0.0, -2_000.0);
        settle(&mut runtime);
        let first_visible = runtime.state.grid.visible_items.start;
        let cell = format!("c{}", first_visible + 8);
        click(&mut runtime, &cell);
        let position = runtime.find(&cell);

        press(&mut runtime, Key::Enter);
        press(&mut runtime, Key::Escape);

        assert!(first_visible > 0);
        assert_eq!(runtime.find(&cell), position);
    }

    #[test]
    fn mounts_and_decodes_only_what_is_near_the_viewport() {
        let mut runtime = runtime(10_000);

        press(&mut runtime, Key::End);
        press(&mut runtime, Key::Home);

        assert!(runtime.find("c0").is_some() && runtime.find("c5000").is_none());
        assert!(runtime.state.thumbnails.usage().textures < 400);
    }

    #[test]
    fn tab_hides_the_panels_and_the_grid_takes_the_width() {
        let mut runtime = runtime(200);
        let columns_with_panels = runtime.state.grid_layout().columns;

        press(&mut runtime, Key::Tab);

        assert!(runtime.find("sidebar").is_none() && runtime.find("inspector").is_none());
        assert!(runtime.state.grid_layout().columns > columns_with_panels);
        press(&mut runtime, Key::Tab);
        assert_eq!(runtime.state.grid_layout().columns, columns_with_panels);
    }

    #[test]
    fn e_and_g_switch_between_single_view_and_grid() {
        let mut runtime = runtime(50);

        type_text(&mut runtime, "e");
        assert!(runtime.find("filmstrip").is_some());
        type_text(&mut runtime, "g");

        assert!(runtime.find("grid").is_some());
    }

    #[test]
    fn a_click_selects_a_cell() {
        let mut runtime = runtime(50);

        click(&mut runtime, "c7");

        assert_eq!(runtime.state.cursor, 7);
    }
}
