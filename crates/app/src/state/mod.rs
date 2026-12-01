mod actions;
mod grid;
mod inspector;
mod loupe;
mod metadata_commands;
mod metadata_sources;
mod selection;
mod toast;

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use cull_core::{CameraInfo, ImageId, ImageRecord, MetadataFields, Orientation, Rating};
use cull_meta::MetadataTemplate;
use rune::Tx;

use crate::keys::Keys;
use crate::library::{self, Item};
use crate::loader::{Loader, ThumbnailCache};
use crate::metadata::{CodeTables, EditedPhotos, MarkScan, MemoryStore};
use crate::shooting_info::ShootingInfo;
use crate::sidebar_layout::SidebarLayout;
use crate::theme::size;

pub(crate) use grid::{GridLayout, GridViewport, grid_row_key};
pub(crate) use inspector::Inspector;
pub(crate) use loupe::Loupe;
pub(crate) use toast::Toast;

const SIDE_PANELS_WIDTH: f32 = size::SIDEBAR + size::INSPECTOR + 2.0 * size::INSET;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Grid,
    Single { zoomed: bool },
}

#[derive(Default)]
pub(crate) struct Folder {
    pub(crate) name: String,
    pub(crate) display_path: String,
}

pub(crate) struct State {
    pub(crate) folder: Folder,
    pub(crate) shows_sample_content: bool,
    pub(crate) panels_visible: bool,
    pub(crate) copying: Range<usize>,
    pub(crate) records: Vec<ImageRecord>,
    pub(crate) cursor: usize,
    pub(crate) view_mode: ViewMode,
    pub(crate) grid: GridViewport,
    pub(crate) loupe: Loupe,
    pub(crate) stage_size: [f32; 2],
    pub(crate) loader: Arc<Loader>,
    pub(crate) thumbnails: ThumbnailCache,
    pub(crate) keys: Keys,
    pub(crate) metadata: EditedPhotos,
    pub(crate) inspector: Inspector,
    pub(crate) codes: CodeTables,
    pub(crate) copied_metadata: Option<MetadataFields>,
    pub(crate) toast: Option<Toast>,
    template: Option<MetadataTemplate>,
    template_values: HashMap<ImageId, MetadataFields>,
    mark_scan: Option<MarkScan>,
    pub(crate) shooting_info: HashMap<ImageId, ShootingInfo>,
    pub(crate) sidebar_layout: SidebarLayout,
    sidebar_layout_file: Option<PathBuf>,
    pub(crate) selection: Vec<usize>,
}

impl State {
    pub(crate) fn new(items: &[Item], loader: Arc<Loader>, keys: Keys, window_width: f32) -> Self {
        let width_beside_panels = window_width - SIDE_PANELS_WIDTH;
        Self {
            folder: Folder::default(),
            shows_sample_content: false,
            panels_visible: true,
            copying: 0..0,
            records: unculled_records(items),
            cursor: 0,
            view_mode: ViewMode::Grid,
            grid: GridViewport::new(width_beside_panels),
            loupe: Loupe::default(),
            stage_size: [width_beside_panels, 600.0],
            loader,
            thumbnails: ThumbnailCache::default(),
            keys,
            metadata: EditedPhotos::new(MemoryStore::default()),
            inspector: Inspector::default(),
            codes: CodeTables::default(),
            copied_metadata: None,
            toast: None,
            template: None,
            template_values: HashMap::new(),
            mark_scan: None,
            shooting_info: HashMap::new(),
            sidebar_layout: SidebarLayout::default(),
            sidebar_layout_file: None,
            selection: Vec::new(),
        }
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

    pub(crate) fn tagged_count(&self) -> usize {
        self.records.iter().filter(|record| record.tagged).count()
    }

    pub(crate) fn is_single_view(&self) -> bool {
        matches!(self.view_mode, ViewMode::Single { .. })
    }

    pub(crate) fn select(&mut self, index: usize) {
        if self.records.is_empty() {
            return;
        }
        let index = index.min(self.image_count() - 1);
        let collapses_a_selection = !self.selection.is_empty();
        self.selection.clear();
        if index != self.cursor || collapses_a_selection {
            self.commit_open_field();
            self.loupe.note_travel(self.cursor, index);
            self.cursor = index;
            self.show_current_photo_in_inspector();
        }
        if self.is_single_view() {
            self.load_loupe_window();
        }
    }

    pub(crate) fn open_single_view(&mut self) {
        if self.records.is_empty() {
            return;
        }
        self.view_mode = ViewMode::Single { zoomed: false };
        self.load_loupe_window();
    }

    pub(crate) fn return_to_grid(&mut self, transaction: &mut Tx) {
        self.view_mode = ViewMode::Grid;
        self.release_loupe_window();
        transaction.scroll_to_instant("grid", 0.0, self.grid.scroll_offset.get());
        self.reveal_cursor_in_grid(transaction);
    }
}

fn unculled_records(items: &[Item]) -> Vec<ImageRecord> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| ImageRecord {
            id: ImageId(index as u64),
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
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::loader::tests::synthetic_items;

    pub(crate) fn five_column_state(count: u32) -> State {
        let items = synthetic_items(count);
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.grid.width = 868.0;
        state
    }
}
