use super::{Browsing, ViewMode};
use crate::state::zoom::ACTUAL_SIZE;
use crate::zoom_geometry::Spot;

pub(crate) struct Zoom {
    pub(in crate::state) level: f32,
    pub(in crate::state) spot: Spot,
    pub(in crate::state) pane_spots: Vec<Spot>,
    pub(in crate::state) drag_travel_applied: Option<[f32; 2]>,
    pub(in crate::state) latest_full_size: Option<(u32, u32)>,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            level: ACTUAL_SIZE,
            spot: Spot::MIDDLE,
            pane_spots: Vec::new(),
            drag_travel_applied: None,
            latest_full_size: None,
        }
    }
}

impl Zoom {
    pub(in crate::state) fn remember_full_size(&mut self, size: (u32, u32)) {
        self.latest_full_size = Some(size);
    }

    pub(in crate::state) fn keep_spots_of_panes(&mut self, kept: &[bool]) {
        let mut kept = kept.iter();
        self.pane_spots
            .retain(|_| kept.next().copied().unwrap_or(false));
    }

    pub(crate) fn is_grabbed(&self) -> bool {
        self.drag_travel_applied.is_some()
    }
}

impl Browsing {
    pub(in crate::state) fn frame_spots(&self) -> &[Spot] {
        match self.view_mode {
            ViewMode::Compare { .. } => &self.zoom.pane_spots,
            ViewMode::Grid | ViewMode::Single { .. } => std::slice::from_ref(&self.zoom.spot),
        }
    }

    pub(in crate::state) fn frame_spots_mut(&mut self) -> &mut [Spot] {
        let zoom = &mut self.zoom;
        match self.view_mode {
            ViewMode::Compare { .. } => {
                zoom.pane_spots.resize(self.compare_panes.len(), zoom.spot);
                &mut zoom.pane_spots
            }
            ViewMode::Grid | ViewMode::Single { .. } => std::slice::from_mut(&mut zoom.spot),
        }
    }
}
