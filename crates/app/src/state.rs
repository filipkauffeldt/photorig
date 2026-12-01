//! What the browser knows and what each [`Action`] does to it.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use cull_core::{Action, CameraInfo, ColorLabel, ImageId, ImageRecord, Orientation, Rating};
use rune::Tx;

use crate::decode::Item;
use crate::keys::Keys;
use crate::loader::{Loader, LoupeEvent, LoupeSlot, ThumbCache};
use crate::theme::size;

/// How many viewports of thumbnails stay decoded on each side of the visible rows. Must exceed
/// the rows Rune keeps mounted (two viewports of overscan), or they would lose their handles.
const RETAIN_VIEWPORTS: usize = 3;
/// How many thumbnails the single view keeps on each side of the current image.
const STRIP_RETAINED: usize = 200;
/// What the sidebar, inspector and sheet inset take from the window's width.
const SIDE_PANELS: f32 = size::SIDEBAR + size::INSPECTOR + 2.0 * size::INSET;

/// Grid geometry for a given viewport width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub columns: usize,
    pub cell_width: f32,
    /// The 4:3 box a picture is fitted into.
    pub frame_height: f32,
    /// A cell and the gap below it.
    pub row_height: f32,
}

impl Layout {
    pub fn for_width(width: f32) -> Self {
        let inner = (width - 2.0 * size::SHEET_PAD).max(size::CELL_MIN);
        let columns = ((inner + size::GAP_X) / (size::CELL_MIN + size::GAP_X)) as usize;
        let cell_width = ((inner - (columns - 1) as f32 * size::GAP_X) / columns as f32).floor();
        let frame_height = (cell_width * 3.0 / 4.0).round();
        Self {
            columns,
            cell_width,
            frame_height,
            row_height: frame_height + size::CAPTION_GAP + size::CAPTION + size::GAP_Y,
        }
    }
}

pub struct LoupeImage {
    pub slot: LoupeSlot,
    /// The full image's size, once decoded.
    pub size: Option<(u32, u32)>,
}

pub struct State {
    /// The folder shown, and where it is.
    pub title: String,
    pub path: String,
    /// Fill the panels with the mockups' sample content, for synthetic images.
    pub sample: bool,
    /// Both side panels; Tab toggles them.
    pub panels: bool,
    /// Images still on their way from a card.
    pub copying: Range<usize>,
    pub records: Vec<ImageRecord>,
    pub loader: Arc<Loader>,
    pub thumbs: ThumbCache,
    pub keys: Keys,
    pub cursor: usize,
    pub loupe_open: bool,
    /// 100% instead of fit-to-window.
    pub zoomed: bool,
    pub loupe: HashMap<usize, LoupeImage>,
    /// Neighbours decoded ahead on each side of the loupe image.
    pub prefetch: usize,
    /// +1 or -1: which way the loupe last moved, so that side is decoded first.
    direction: isize,
    pub grid_width: f32,
    pub stage_size: [f32; 2],
    /// The grid's scroll position, kept while the loupe replaces it.
    pub grid_offset: Rc<Cell<f32>>,
    /// Item indices in the visible rows.
    pub visible: Range<usize>,
}

impl State {
    pub fn new(items: Vec<Item>, loader: Arc<Loader>, keys: Keys, window_width: f32) -> Self {
        let records = items
            .iter()
            .enumerate()
            .map(|(i, item)| ImageRecord {
                id: ImageId(i as u64),
                path: item.path(),
                companion: None,
                source: None,
                capture_time: None,
                camera: CameraInfo::default(),
                orientation: Orientation::Normal,
                file_size: 0,
                tagged: false,
                rating: Rating(0),
                label: None,
            })
            .collect();
        Self {
            title: String::new(),
            path: String::new(),
            sample: false,
            panels: true,
            copying: 0..0,
            records,
            loader,
            thumbs: ThumbCache::default(),
            keys,
            cursor: 0,
            loupe_open: false,
            zoomed: false,
            loupe: HashMap::new(),
            prefetch: 1,
            direction: 1,
            // Until the first layouts report them.
            grid_width: window_width - SIDE_PANELS,
            stage_size: [window_width - SIDE_PANELS, 600.0],
            grid_offset: Rc::default(),
            visible: 0..0,
        }
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn layout(&self) -> Layout {
        Layout::for_width(self.grid_width)
    }

    pub fn name(&self, index: usize) -> String {
        self.records[index]
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    /// The grid reports its visible rows: aim the decoders there and drop far-off thumbnails.
    pub fn show_rows(&mut self, rows: Range<usize>) {
        let columns = self.layout().columns;
        self.visible = (rows.start * columns).min(self.len())..(rows.end * columns).min(self.len());
        let margin = self.visible.len().max(columns * 4) * RETAIN_VIEWPORTS;
        self.thumbs
            .retain_around(self.visible.clone(), margin, &self.loader);
    }

    pub fn select(&mut self, index: usize) {
        if self.records.is_empty() {
            return;
        }
        let index = index.min(self.len() - 1);
        if index != self.cursor {
            self.direction = if index > self.cursor { 1 } else { -1 };
            self.cursor = index;
        }
        if self.loupe_open {
            self.update_loupe();
        }
    }

    pub fn open_loupe(&mut self) {
        if !self.records.is_empty() {
            self.loupe_open = true;
            self.update_loupe();
        }
    }

    pub fn close_loupe(&mut self, tx: &mut Tx) {
        self.loupe_open = false;
        self.zoomed = false;
        self.loupe.clear();
        self.loader.want_loupe(&[]);
        tx.scroll_to_instant("grid", 0.0, self.grid_offset.get());
        self.reveal_cursor(tx);
    }

    pub fn reveal_cursor(&self, tx: &mut Tx) {
        tx.scroll_into_view(format!("r{}", self.cursor / self.layout().columns));
    }

    /// The images the loupe should hold: the current one, then its neighbours, ahead first.
    fn loupe_window(&self) -> Vec<usize> {
        let step = |distance: usize, direction: isize| {
            self.cursor
                .checked_add_signed(distance as isize * direction)
                .filter(|&i| i < self.len())
        };
        let mut wanted = vec![self.cursor];
        for distance in 1..=self.prefetch {
            wanted.extend(step(distance, self.direction));
            wanted.extend(step(distance, -self.direction));
        }
        wanted
    }

    fn update_loupe(&mut self) {
        // The filmstrip asks for thumbnails as it walks, with no grid to report what's visible.
        self.thumbs
            .retain_around(self.cursor..self.cursor + 1, STRIP_RETAINED, &self.loader);
        let wanted = self.loupe_window();
        self.loupe.retain(|i, _| wanted.contains(i));
        let work: Vec<(usize, LoupeSlot, bool)> = wanted
            .iter()
            .map(|&i| {
                let fresh = !self.loupe.contains_key(&i);
                let image = self.loupe.entry(i).or_insert_with(|| LoupeImage {
                    slot: LoupeSlot::default(),
                    size: None,
                });
                (i, image.slot.clone(), fresh)
            })
            .collect();
        self.loader.want_loupe(&work);
    }

    pub fn set_zoom(&mut self, zoomed: bool, tx: &mut Tx) {
        self.zoomed = zoomed;
        if zoomed {
            self.center_zoom(tx);
        }
    }

    /// Scrolls the 100% view to the middle of the image.
    fn center_zoom(&self, tx: &mut Tx) {
        let Some((width, height)) = self.loupe.get(&self.cursor).and_then(|i| i.size) else {
            return;
        };
        let scale = tx.scale().max(1.0);
        let offset = |image: u32, stage: f32| ((image as f32 / scale - stage) / 2.0).max(0.0);
        tx.scroll_to_instant(
            "zoom",
            offset(width, self.stage_size[0]),
            offset(height, self.stage_size[1]),
        );
    }

    /// Applies what the loader reports. True when the view should run again.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for event in self.loader.take_events() {
            match event {
                LoupeEvent::Full {
                    index,
                    width,
                    height,
                } => {
                    if let Some(image) = self.loupe.get_mut(&index) {
                        image.size = Some((width, height));
                        changed = true;
                        if self.zoomed && index == self.cursor {
                            self.center_zoom(tx);
                        }
                    }
                }
                LoupeEvent::Failed { index, error } => {
                    eprintln!("loupe {}: {error}", self.name(index));
                }
            }
        }
        changed
    }

    /// Runs `action`. False when it does nothing here, so the key stays available.
    pub fn apply(&mut self, action: Action, tx: &mut Tx) -> bool {
        use Action::*;
        if action == TogglePanels {
            self.panels = !self.panels;
            return true;
        }
        if self.records.is_empty() {
            return false;
        }
        let columns = self.layout().columns;
        let cursor = self.cursor;
        let last = self.len() - 1;
        let target = match action {
            NextImage => Some((cursor + 1).min(last)),
            PrevImage => Some(cursor.saturating_sub(1)),
            NextRow if !self.loupe_open => Some(if cursor + columns <= last {
                cursor + columns
            } else {
                cursor
            }),
            PrevRow if !self.loupe_open => Some(if cursor >= columns {
                cursor - columns
            } else {
                cursor
            }),
            FirstImage => Some(0),
            LastImage => Some(last),
            _ => None,
        };
        if let Some(target) = target {
            self.select(target);
            if !self.loupe_open {
                self.reveal_cursor(tx);
            }
            return true;
        }
        let record = &mut self.records[cursor];
        match action {
            ToggleTag => record.tagged = !record.tagged,
            Rate0 => record.rating = Rating(0),
            Rate1 => record.rating = Rating(1),
            Rate2 => record.rating = Rating(2),
            Rate3 => record.rating = Rating(3),
            Rate4 => record.rating = Rating(4),
            Rate5 => record.rating = Rating(5),
            LabelRed => toggle(&mut record.label, ColorLabel::Red),
            LabelYellow => toggle(&mut record.label, ColorLabel::Yellow),
            LabelGreen => toggle(&mut record.label, ColorLabel::Green),
            LabelBlue => toggle(&mut record.label, ColorLabel::Blue),
            LabelPurple => toggle(&mut record.label, ColorLabel::Purple),
            LabelClear => record.label = None,
            OpenLoupe | SingleView if !self.loupe_open => self.open_loupe(),
            CloseLoupe | GridView if self.loupe_open => self.close_loupe(tx),
            ZoomToggle if self.loupe_open => self.set_zoom(!self.zoomed, tx),
            _ => return false,
        }
        true
    }
}

/// Setting the label an image already has removes it.
fn toggle(label: &mut Option<ColorLabel>, to: ColorLabel) {
    *label = (*label != Some(to)).then_some(to);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(count: u32) -> State {
        let items: Vec<Item> = (0..count).map(Item::Synthetic).collect();
        let loader = Arc::new(Loader::new(items.clone().into(), false));
        let mut state = State::new(items, loader, Keys::new(None), 1440.0);
        // Five columns.
        state.grid_width = 868.0;
        state
    }

    fn apply(state: &mut State, action: Action) -> bool {
        state.apply(action, &mut Tx::default())
    }

    #[test]
    fn columns_follow_the_width() {
        // The mockup: five columns beside both panels in a 1440 pt window.
        assert_eq!(Layout::for_width(868.0).columns, 5);
        assert_eq!(Layout::for_width(1600.0).columns, 9);
        assert_eq!(Layout::for_width(100.0).columns, 1);
    }

    #[test]
    fn row_moves_stop_at_the_edges() {
        let mut s = state(12);

        apply(&mut s, Action::PrevRow);
        assert_eq!(s.cursor, 0);
        apply(&mut s, Action::NextRow);
        apply(&mut s, Action::NextRow);
        apply(&mut s, Action::NextRow);
        assert_eq!(s.cursor, 10);
        apply(&mut s, Action::LastImage);
        apply(&mut s, Action::NextImage);
        assert_eq!(s.cursor, 11);
    }

    #[test]
    fn culling_marks_the_current_image() {
        let mut s = state(3);
        s.select(1);

        apply(&mut s, Action::ToggleTag);
        apply(&mut s, Action::Rate4);
        apply(&mut s, Action::LabelRed);

        let record = &s.records[1];
        assert_eq!(
            (record.tagged, record.rating, record.label),
            (true, Rating(4), Some(ColorLabel::Red))
        );
        apply(&mut s, Action::LabelRed);
        assert_eq!(s.records[1].label, None);
        assert!(!s.records[0].tagged);
    }

    #[test]
    fn the_loupe_holds_its_neighbours_with_the_travel_direction_first() {
        let mut s = state(10);
        s.select(5);
        apply(&mut s, Action::OpenLoupe);

        apply(&mut s, Action::PrevImage);

        assert_eq!(s.loupe_window(), [4, 3, 5]);
        let mut held: Vec<usize> = s.loupe.keys().copied().collect();
        held.sort_unstable();
        assert_eq!(held, [3, 4, 5]);
        apply(&mut s, Action::CloseLoupe);
        assert!(s.loupe.is_empty() && !s.loupe_open);
    }

    #[test]
    fn views_and_panels_switch_by_action() {
        let mut s = state(3);

        apply(&mut s, Action::SingleView);
        apply(&mut s, Action::TogglePanels);

        assert!(s.loupe_open && !s.panels);
        apply(&mut s, Action::GridView);
        assert!(!s.loupe_open);
    }

    #[test]
    fn actions_that_mean_nothing_here_are_not_taken() {
        let mut s = state(3);

        assert!(!apply(&mut s, Action::ZoomToggle));
        assert!(!apply(&mut s, Action::CloseLoupe));
        assert!(!apply(&mut s, Action::Ingest));
    }
}
