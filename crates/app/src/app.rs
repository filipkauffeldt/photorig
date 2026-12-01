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
use crate::view;

pub const WINDOW: (f32, f32) = (1280.0, 800.0);

pub struct Options {
    pub folder: Option<PathBuf>,
    pub synthetic: u32,
    pub keymap: Option<PathBuf>,
    pub prefetch: usize,
    pub bench: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: None,
            synthetic: 10_000,
            keymap: None,
            prefetch: 1,
            bench: false,
        }
    }
}

impl Options {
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
    let spec = AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: SCENES,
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
    match state.keys.action(event, tx) {
        Some(action) => state.apply(action, tx),
        None => false,
    }
}

/// States for `--scene`.
const SCENES: &[(&str, fn(&mut State))] = &[
    ("marked", marked),
    ("loupe", |s| {
        marked(s);
        s.select(1);
        s.open_loupe();
    }),
    ("zoom", |s| {
        s.select(2);
        s.open_loupe();
        s.apply(Action::ZoomToggle, &mut Tx::default());
    }),
    // Cells as they look before their thumbnails arrive.
    ("placeholders", |s| {
        marked(s);
        s.loader = Arc::new(Loader::new(Vec::new().into(), false));
    }),
];

/// A few culled images, to show every mark.
fn marked(s: &mut State) {
    let labels = [
        ColorLabel::Red,
        ColorLabel::Yellow,
        ColorLabel::Green,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];
    for (i, record) in s.records.iter_mut().enumerate().take(40) {
        record.tagged = i % 3 == 1;
        record.rating = Rating(if i % 2 == 1 { (i % 5 + 1) as u8 } else { 0 });
        record.label = (i % 4 == 1).then(|| labels[i / 4 % labels.len()]);
    }
}
