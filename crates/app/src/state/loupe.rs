use std::collections::HashMap;

use rune::Tx;

use super::{State, ViewMode};
use crate::loader::{LoupeRequest, LoupeResolution, LoupeTextures};
use crate::theme::size;

const FILMSTRIP_RETAINED_THUMBNAILS: usize = 200;
const ZOOM_LEVELS: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];
const SAME_ZOOM: f32 = 0.001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Travel {
    Forward,
    Backward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoomStep {
    In,
    Out,
}

pub(crate) struct LoupeImage {
    pub(crate) textures: LoupeTextures,
    pub(crate) full_size: Option<(u32, u32)>,
    resolution: LoupeResolution,
}

pub(crate) struct Loupe {
    pub(crate) images: HashMap<usize, LoupeImage>,
    pub(crate) prefetch: usize,
    pub(crate) zoom_level: f32,
    travel: Travel,
}

impl Default for Loupe {
    fn default() -> Self {
        Self {
            images: HashMap::new(),
            prefetch: 1,
            zoom_level: 1.0,
            travel: Travel::Forward,
        }
    }
}

impl Loupe {
    pub(super) fn note_travel(&mut self, from: usize, to: usize) {
        self.travel = if to > from {
            Travel::Forward
        } else {
            Travel::Backward
        };
    }

    fn window(&self, position: usize, photo_count: usize) -> Vec<usize> {
        let ahead: isize = match self.travel {
            Travel::Forward => 1,
            Travel::Backward => -1,
        };
        let neighbour = |distance: usize, direction: isize| {
            position
                .checked_add_signed(distance as isize * direction)
                .filter(|&neighbour| neighbour < photo_count)
        };
        let mut window = vec![position];
        for distance in 1..=self.prefetch {
            window.extend(neighbour(distance, ahead));
            window.extend(neighbour(distance, -ahead));
        }
        window
    }
}

fn scroll_offset_centering(anchor: f32, content_length: f32, stage_length: f32) -> f32 {
    (anchor - stage_length / 2.0).clamp(0.0, (content_length - stage_length).max(0.0))
}

fn next_zoom(current: Option<f32>, fit: f32, step: ZoomStep) -> Option<f32> {
    match step {
        ZoomStep::In => {
            let from = current.unwrap_or(fit);
            ZOOM_LEVELS
                .into_iter()
                .find(|&level| level > from + SAME_ZOOM)
                .or(current)
        }
        ZoomStep::Out => {
            let from = current?;
            ZOOM_LEVELS
                .into_iter()
                .rev()
                .find(|&level| level < from - SAME_ZOOM && level > fit)
        }
    }
}

impl State {
    pub(super) fn load_loupe_window(&mut self) {
        let wanted = self.photos_wanted_by_the_loupe();
        self.loupe
            .images
            .retain(|index, _| wanted.iter().any(|(wanted, _)| wanted == index));
        let requests: Vec<LoupeRequest> = wanted
            .into_iter()
            .map(|(index, resolution)| self.request_loupe_image(index, resolution))
            .collect();
        self.loader.want_loupe(&requests);
    }

    fn photos_wanted_by_the_loupe(&self) -> Vec<(usize, LoupeResolution)> {
        if self.view_mode == ViewMode::Compare {
            return self
                .compare_panes
                .iter()
                .map(|&index| (index, LoupeResolution::Screen))
                .collect();
        }
        let Some(position) = self.order.position_of(self.cursor) else {
            return Vec::new();
        };
        self.retain_thumbnails_around(position..position + 1, FILMSTRIP_RETAINED_THUMBNAILS);
        self.loupe
            .window(position, self.order.len())
            .into_iter()
            .filter_map(|position| self.order.get(position))
            .map(|index| (index, LoupeResolution::Full))
            .collect()
    }

    fn request_loupe_image(&mut self, index: usize, resolution: LoupeResolution) -> LoupeRequest {
        let is_missing = !self.loupe.images.contains_key(&index);
        let image = self
            .loupe
            .images
            .entry(index)
            .or_insert_with(|| LoupeImage {
                textures: LoupeTextures::default(),
                full_size: None,
                resolution,
            });
        let needs_upgrade =
            resolution == LoupeResolution::Full && image.resolution == LoupeResolution::Screen;
        if needs_upgrade {
            image.resolution = LoupeResolution::Full;
        }
        LoupeRequest {
            index,
            textures: image.textures.clone(),
            resolution: image.resolution,
            is_new: is_missing || needs_upgrade,
        }
    }

    pub(super) fn release_loupe_window(&mut self) {
        self.loupe.images.clear();
        self.loader.want_loupe(&[]);
    }

    pub(crate) fn set_zoom(&mut self, zoomed: bool, transaction: &mut Tx) {
        self.view_mode = ViewMode::Single { zoomed };
        if zoomed {
            self.scroll_zoom_to_focus_or_center(transaction);
        }
    }

    pub(crate) fn toggle_actual_size(&mut self, zoomed: bool, transaction: &mut Tx) {
        self.loupe.zoom_level = 1.0;
        self.set_zoom(!zoomed, transaction);
    }

    pub(super) fn step_zoom(&mut self, zoomed: bool, step: ZoomStep, transaction: &mut Tx) {
        let current = zoomed.then_some(self.loupe.zoom_level);
        let next = next_zoom(current, self.fit_zoom(transaction.scale()), step);
        if let Some(level) = next {
            self.loupe.zoom_level = level;
        }
        self.set_zoom(next.is_some(), transaction);
    }

    pub(crate) fn zoomed_content_size(&self, display_scale: f32) -> Option<(f32, f32)> {
        let (width, height) = self.loupe.images.get(&self.cursor)?.full_size?;
        let points = |pixels: u32| pixels as f32 * self.loupe.zoom_level / display_scale.max(1.0);
        let (width, height) = (points(width), points(height));
        match self.turns_of(self.cursor).swaps_sides() {
            true => Some((height, width)),
            false => Some((width, height)),
        }
    }

    fn fit_zoom(&self, display_scale: f32) -> f32 {
        let Some((width, height)) = self.zoomed_content_size(display_scale) else {
            return 0.0;
        };
        let at_actual_size = |side: f32| side / self.loupe.zoom_level;
        let stage_width = self.stage_size[0] - 2.0 * size::SHEET_PAD;
        (stage_width / at_actual_size(width)).min(self.stage_size[1] / at_actual_size(height))
    }

    fn scroll_zoom_to_focus_or_center(&self, transaction: &mut Tx) {
        let Some((width, height)) = self.zoomed_content_size(transaction.scale()) else {
            return;
        };
        let (anchor_x, anchor_y) = self
            .focus_center_in_picture_of(self.cursor, width, height)
            .unwrap_or((width / 2.0, height / 2.0));
        transaction.scroll_to_instant(
            "zoom",
            scroll_offset_centering(anchor_x, width, self.stage_size[0]),
            scroll_offset_centering(anchor_y, height, self.stage_size[1]),
        );
    }

    pub(super) fn record_full_size(
        &mut self,
        index: usize,
        size: (u32, u32),
        transaction: &mut Tx,
    ) -> bool {
        let Some(image) = self.loupe.images.get_mut(&index) else {
            return false;
        };
        let decoded_for_dropped_textures = image.textures.full.size() != size;
        if decoded_for_dropped_textures {
            return false;
        }
        image.full_size = Some(size);
        if index == self.cursor && self.view_mode == (ViewMode::Single { zoomed: true }) {
            self.scroll_zoom_to_focus_or_center(transaction);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cull_core::Action;
    use rune::Tx;

    use super::*;
    use crate::loader::Loader;
    use crate::state::tests::five_column_state;

    #[test]
    fn holds_the_neighbours_with_the_travel_direction_first() {
        let mut state = five_column_state(10);
        state.select(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        state.apply(Action::PrevImage, &mut Tx::default());

        assert_eq!(state.loupe.window(4, 10), [4, 3, 5]);
        let mut held: Vec<usize> = state.loupe.images.keys().copied().collect();
        held.sort_unstable();
        assert_eq!(held, [3, 4, 5]);
    }

    #[test]
    fn ignores_a_decode_that_finished_for_textures_it_no_longer_holds() {
        let mut state = five_column_state(3);
        state.loader = Arc::new(Loader::new(Vec::new().into(), true));
        state.apply(Action::OpenLoupe, &mut Tx::default());

        let changed = state.record_full_size(0, (6048, 4024), &mut Tx::default());

        assert!(!changed);
        assert_eq!(state.loupe.images[&0].full_size, None);
    }

    #[test]
    fn releases_its_images_on_return_to_the_grid() {
        let mut state = five_column_state(10);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        state.apply(Action::CloseLoupe, &mut Tx::default());

        assert!(state.loupe.images.is_empty());
    }

    #[test]
    fn scrolling_to_the_middle_of_the_content_centres_it_in_the_stage() {
        assert_eq!(scroll_offset_centering(3000.0, 6000.0, 1000.0), 2500.0);
    }

    #[test]
    fn scrolling_to_a_point_near_an_edge_stops_at_that_edge() {
        assert_eq!(scroll_offset_centering(100.0, 6000.0, 1000.0), 0.0);
        assert_eq!(scroll_offset_centering(5900.0, 6000.0, 1000.0), 5000.0);
    }

    #[test]
    fn content_smaller_than_the_stage_does_not_scroll() {
        assert_eq!(scroll_offset_centering(300.0, 600.0, 1000.0), 0.0);
    }

    #[test]
    fn zoom_steps_climb_from_fit_and_fall_back_to_it() {
        let fit = 0.18;

        assert_eq!(next_zoom(None, fit, ZoomStep::In), Some(0.25));
        assert_eq!(next_zoom(Some(1.0), fit, ZoomStep::In), Some(2.0));
        assert_eq!(next_zoom(Some(4.0), fit, ZoomStep::In), Some(4.0));
        assert_eq!(next_zoom(Some(0.5), fit, ZoomStep::Out), Some(0.25));
        assert_eq!(next_zoom(Some(0.25), fit, ZoomStep::Out), None);
        assert_eq!(next_zoom(None, fit, ZoomStep::Out), None);
    }
}
