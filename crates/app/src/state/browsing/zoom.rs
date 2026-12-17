use super::{Browsing, ViewMode};
use crate::state::zoom::{ACTUAL_SIZE, ZoomFrame};
use crate::zoom_geometry::{Spot, Viewport};

pub(super) struct Zoom {
    level: f32,
    spot: Spot,
    pane_spots: Vec<Spot>,
    drag_travel_applied: Option<[f32; 2]>,
    latest_full_size: Option<(u32, u32)>,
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
    pub(super) fn keep_spots_of_panes(&mut self, kept: &[bool]) {
        let mut kept = kept.iter();
        self.pane_spots
            .retain(|_| kept.next().copied().unwrap_or(false));
    }
}

impl Browsing {
    pub(crate) fn zoomed_level(&self) -> Option<f32> {
        let zoomed = matches!(
            self.view_mode,
            ViewMode::Single { zoomed: true } | ViewMode::Compare { zoomed: true }
        );
        zoomed.then_some(self.zoom.level)
    }

    pub(crate) fn zoom_is_grabbed(&self) -> bool {
        self.zoom.drag_travel_applied.is_some()
    }

    pub(in crate::state) fn latest_full_size(&self) -> Option<(u32, u32)> {
        self.zoom.latest_full_size
    }

    pub(in crate::state) fn remember_full_size(&mut self, size: (u32, u32)) {
        self.zoom.latest_full_size = Some(size);
    }

    pub(in crate::state) fn show_zoom(&mut self, target: Option<f32>) {
        match target {
            Some(level) => self.zoom.level = level,
            None => self.zoom.drag_travel_applied = None,
        }
        let zoomed = target.is_some();
        self.view_mode = match self.view_mode {
            ViewMode::Grid => ViewMode::Grid,
            ViewMode::Single { .. } => ViewMode::Single { zoomed },
            ViewMode::Compare { .. } => ViewMode::Compare { zoomed },
        };
    }

    pub(in crate::state) fn grab_zoomed_picture(&mut self) {
        self.zoom.drag_travel_applied = Some([0.0, 0.0]);
    }

    pub(in crate::state) fn release_zoomed_picture(&mut self) {
        self.zoom.drag_travel_applied = None;
    }

    pub(in crate::state) fn take_new_drag_travel(&mut self, travel: [f32; 2]) -> Option<[f32; 2]> {
        let applied = self.zoom.drag_travel_applied.replace(travel)?;
        Some([travel[0] - applied[0], travel[1] - applied[1]])
    }

    pub(in crate::state) fn frame_spots(&self) -> &[Spot] {
        match self.view_mode {
            ViewMode::Compare { .. } => &self.zoom.pane_spots,
            ViewMode::Grid | ViewMode::Single { .. } => std::slice::from_ref(&self.zoom.spot),
        }
    }

    pub(in crate::state) fn move_each_spot(
        &mut self,
        frames: &[ZoomFrame],
        moved: impl Fn(Spot, [f32; 2], Viewport) -> Spot,
    ) {
        for (spot, frame) in self.frame_spots_mut().iter_mut().zip(frames) {
            if let Some(picture) = frame.picture_at_actual_size {
                *spot = moved(*spot, picture, frame.viewport);
            }
        }
    }

    pub(in crate::state) fn aim_zoom_at_the_middle(&mut self) {
        self.zoom.spot = Spot::MIDDLE;
    }

    pub(in crate::state) fn aim_each_frame_at(&mut self, spot_of: impl Fn(usize) -> Option<Spot>) {
        let active = spot_of(self.cursor).unwrap_or(Spot::MIDDLE);
        self.zoom.spot = active;
        if self.is_compare() {
            self.zoom.pane_spots = self
                .compare_panes
                .iter()
                .map(|&index| spot_of(index).unwrap_or(active))
                .collect();
        }
    }

    fn frame_spots_mut(&mut self) -> &mut [Spot] {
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
