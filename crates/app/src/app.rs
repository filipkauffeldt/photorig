//! Wiring: options to state, state to a Rune app.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use cull_core::{Action, ColorLabel, Rating};
use rune::{App, AppSpec, KeyEvent, Tx, Waker};

use crate::decode::{self, Item};
use crate::keys::{self, Keys};
use crate::loader::Loader;
use crate::state::State;
use crate::{sample, theme, view};

pub const WINDOW: (f32, f32) = (1440.0, 900.0);

pub struct Options {
    pub folder: Option<PathBuf>,
    pub synthetic: u32,
    pub keymap: Option<PathBuf>,
    pub prefetch: usize,
    pub bench: bool,
    /// Device pixels per point for `--bench`.
    pub bench_scale: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: None,
            synthetic: 10_000,
            keymap: None,
            prefetch: 1,
            bench: false,
            bench_scale: 2.0,
        }
    }
}

impl Options {
    /// The folder's name and where it is, for the header and footer.
    fn place(&self) -> (String, String) {
        let Some(dir) = &self.folder else {
            let (name, _) = sample::FOLDERS[0];
            return (name.into(), format!("~/Pictures/2026/{name}"));
        };
        let full = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        let name = full.file_name().map_or_else(
            || full.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let path = match dirs::home_dir().and_then(|home| {
            let below = full.strip_prefix(home).ok()?;
            Some(format!("~/{}", below.display()))
        }) {
            Some(short) => short,
            None => full.display().to_string(),
        };
        (name, path)
    }

    pub fn items(&self) -> Result<Vec<Item>> {
        match &self.folder {
            Some(dir) => decode::scan_folder(dir),
            None => Ok((0..self.synthetic).map(Item::Synthetic).collect()),
        }
    }
}

/// The app, ready to run or to drive headless.
pub fn build(options: &Options) -> Result<App<State>> {
    let items = options.items()?;
    let keymap = options.keymap.clone().or_else(keys::default_path);
    let keys = Keys::load(keymap.as_deref());
    for warning in &keys.warnings {
        eprintln!("keymap: {warning}");
    }
    let prefetch = options.prefetch;
    let (title, path) = options.place();
    let sample = options.folder.is_none();
    let spec = AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new("Culling Experiment", WINDOW, unused_init, view::view)
    };
    Ok(App::new(spec)
        .init(move || {
            // A one-frame `--snap` needs images decoded before the frame that first shows them.
            // `headless_run` answers from `init` on, so it can't be asked any earlier.
            let inline = rune::tooling::headless_run().is_some();
            let loader = Arc::new(Loader::new(items.clone().into(), inline));
            let mut state = State::new(items, loader, keys, WINDOW.0);
            state.prefetch = prefetch;
            state.title = title;
            state.path = path;
            state.sample = sample;
            state
        })
        // Capture, so a cell that took focus from a click can't swallow arrows or Return.
        .on_key_capture(on_key))
}

fn unused_init() -> State {
    unreachable!("App::init builds the state")
}

fn setup(state: &mut State, waker: Waker) {
    state.loader.set_waker(waker);
}

fn poll(state: &mut State, _: f64, tx: &mut Tx) -> bool {
    state.poll(tx)
}

fn on_key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(action) = state.keys.action(event, tx) else {
        return false;
    };
    // Culling never waits on an animation.
    tx.instant();
    state.apply(action, tx)
}

/// States for `--scene`, matching the mockups where there is one.
const SCENES: &[(&str, fn(&mut State))] = &[
    ("marked", marked),
    ("single", |s| {
        marked(s);
        s.open_loupe();
    }),
    ("tab", |s| {
        marked(s);
        s.panels = false;
    }),
    ("zoom", |s| {
        s.select(2);
        s.open_loupe();
        s.apply(Action::ZoomToggle, &mut Tx::default());
    }),
];

/// A few culled images, to show every mark, the third selected and some still copying.
fn marked(s: &mut State) {
    let labels = [
        ColorLabel::Red,
        ColorLabel::Green,
        ColorLabel::Yellow,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];
    for (i, record) in s.records.iter_mut().enumerate().take(21) {
        record.tagged = i % 5 == 0 || i == 2;
        record.rating = Rating(if i % 2 == 0 { (i % 5 + 1) as u8 } else { 0 });
        record.label = (i % 4 == 2).then(|| labels[i / 4 % labels.len()]);
    }
    s.copying = 21..25;
    s.select(2);
}

#[cfg(test)]
mod tests {
    use cull_core::Rating;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::*;

    const SIZE: (f32, f32) = (1280.0, 800.0);

    fn runtime(count: u32) -> Runtime<State> {
        let options = Options {
            synthetic: count,
            // Not the developer's own bindings.
            keymap: Some("no-such-keymap.toml".into()),
            ..Options::default()
        };
        let mut rt = build(&options)
            .unwrap()
            .headless_runtime(SIZE, Env::new(true, 1.0));
        frames(&mut rt);
        rt
    }

    /// Enough frames for a commit, its layout callbacks and any scroll it asked for.
    fn frames(rt: &mut Runtime<State>) {
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
    }

    fn press(rt: &mut Runtime<State>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        frames(rt);
    }

    fn typed(rt: &mut Runtime<State>, text: &str) {
        press(rt, Key::Text(text.into()));
    }

    /// Whether the cell is mounted and on screen.
    fn on_screen(rt: &Runtime<State>, key: &str) -> bool {
        rt.find(key)
            .is_some_and(|(_, y)| (0.0..SIZE.1).contains(&y))
    }

    #[test]
    fn keys_move_cull_and_open_the_loupe() {
        let mut rt = runtime(200);

        press(&mut rt, Key::Right);
        typed(&mut rt, "t");
        typed(&mut rt, "3");
        press(&mut rt, Key::Enter);

        assert!(rt.state.loupe_open);
        let record = &rt.state.records[1];
        assert_eq!((record.tagged, record.rating), (true, Rating(3)));
        typed(&mut rt, "z");
        assert!(rt.state.zoomed);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.loupe_open && !rt.state.zoomed);
    }

    #[test]
    fn the_grid_follows_the_cursor_and_comes_back_to_it_from_the_loupe() {
        let mut rt = runtime(10_000);

        press(&mut rt, Key::End);

        assert_eq!(rt.state.cursor, 9_999);
        assert!(on_screen(&rt, "c9999"), "End scrolls to the last cell");
        press(&mut rt, Key::Enter);
        press(&mut rt, Key::Left);
        press(&mut rt, Key::Escape);
        assert!(on_screen(&rt, "c9998"), "closing the loupe returns to it");
    }

    #[test]
    fn a_trip_to_the_loupe_leaves_the_grid_where_it_was() {
        let mut rt = runtime(1_000);
        rt.wheel_xy(SIZE.0 / 2.0, SIZE.1 / 2.0, 0.0, -2_000.0);
        frames(&mut rt);
        let visible = rt.state.visible.clone();
        let key = format!("c{}", visible.start + 8);
        let (x, y) = rt.find(&key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frames(&mut rt);

        press(&mut rt, Key::Enter);
        press(&mut rt, Key::Escape);

        assert!(visible.start > 0, "the wheel scrolled");
        assert_eq!(rt.find(&key), Some((x, y)));
    }

    #[test]
    fn only_rows_near_the_viewport_are_mounted_and_decoded() {
        let mut rt = runtime(10_000);

        press(&mut rt, Key::End);
        press(&mut rt, Key::Home);

        assert!(rt.find("c0").is_some() && rt.find("c5000").is_none());
        let (held, _) = rt.state.thumbs.usage();
        assert!(held < 400, "{held} thumbnails held for 10,000 images");
    }

    #[test]
    fn tab_hides_the_panels_and_the_grid_takes_the_width() {
        let mut rt = runtime(200);
        let columns = rt.state.layout().columns;
        assert!(rt.find("sidebar").is_some() && rt.find("inspector").is_some());

        press(&mut rt, Key::Tab);

        assert!(rt.find("sidebar").is_none() && rt.find("inspector").is_none());
        assert!(rt.state.layout().columns > columns);
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.layout().columns, columns);
    }

    #[test]
    fn e_and_g_switch_between_single_and_grid() {
        let mut rt = runtime(50);

        typed(&mut rt, "e");
        assert!(rt.state.loupe_open && rt.find("filmstrip").is_some());
        typed(&mut rt, "g");

        assert!(!rt.state.loupe_open);
    }

    #[test]
    fn a_click_selects_a_cell() {
        let mut rt = runtime(50);
        let (x, y) = rt.find("c7").unwrap();

        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frames(&mut rt);

        assert_eq!(rt.state.cursor, 7);
    }
}
