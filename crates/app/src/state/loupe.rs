use std::collections::HashMap;

use rune::Pixels;

use super::{State, Travel};
use crate::detail_region::{PixelBounds, Region};
use crate::loader::{LoupeRequest, LoupeResolution, LoupeTextures, MarksPriority};

const FILMSTRIP_RETAINED_THUMBNAILS: usize = 200;

pub(crate) struct LoupeImage {
    pub(crate) textures: LoupeTextures,
    pub(crate) full_size: Option<(u32, u32)>,
    pub(crate) detail: Option<Region>,
    resolution: LoupeResolution,
}

impl LoupeImage {
    pub(super) fn detail_requested(&self) -> Option<Region> {
        match self.resolution {
            LoupeResolution::Detail(region) => Some(region),
            LoupeResolution::Screen | LoupeResolution::Stage => None,
        }
    }

    fn holds_what_it_asked_for(&self) -> bool {
        match self.resolution {
            LoupeResolution::Screen | LoupeResolution::Stage => {
                self.textures.holds_the_screen_picture()
            }
            LoupeResolution::Detail(region) => {
                self.detail.is_some_and(|held| held.contains(&region))
            }
        }
    }

    fn change_resolution(&mut self, wanted: LoupeResolution) {
        if must_release_full_pixels(self.resolution, wanted) {
            self.textures.full = Pixels::default();
            self.textures.detail_marks.release();
            self.detail = None;
        }
        self.resolution = wanted;
    }
}

fn must_release_full_pixels(held: LoupeResolution, wanted: LoupeResolution) -> bool {
    let keeps_showing_the_old_detail = matches!(
        (held, wanted),
        (LoupeResolution::Detail(_), LoupeResolution::Detail(_))
    );
    held != wanted && held != LoupeResolution::Screen && !keeps_showing_the_old_detail
}

fn must_decode(
    held: LoupeResolution,
    wanted: LoupeResolution,
    holds_the_screen_picture: bool,
) -> bool {
    let zooms_out =
        matches!(held, LoupeResolution::Detail(_)) && !matches!(wanted, LoupeResolution::Detail(_));
    match zooms_out {
        true => !holds_the_screen_picture,
        false => held != wanted && wanted != LoupeResolution::Screen,
    }
}

pub(crate) struct Loupe {
    pub(crate) images: HashMap<usize, LoupeImage>,
    pub(crate) prefetch: usize,
}

impl Default for Loupe {
    fn default() -> Self {
        Self {
            images: HashMap::new(),
            prefetch: 1,
        }
    }
}

impl Loupe {
    fn window(&self, position: usize, photo_count: usize, travel: Travel) -> Vec<usize> {
        let ahead: isize = match travel {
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

impl State {
    pub(super) fn load_loupe_window(&mut self) {
        self.read_shooting_info_without_blocking(self.browsing.cursor());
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
        if self.browsing.is_compare() {
            return self.pane_resolutions();
        }
        let Some(position) = self.browsing.order().position_of(self.browsing.cursor()) else {
            return Vec::new();
        };
        self.retain_thumbnails_around(position..position + 1, FILMSTRIP_RETAINED_THUMBNAILS);
        self.loupe
            .window(
                position,
                self.browsing.order().len(),
                self.browsing.travel(),
            )
            .into_iter()
            .filter_map(|position| self.browsing.order().get(position))
            .map(|index| (index, self.single_view_resolution_of(index)))
            .collect()
    }

    fn single_view_resolution_of(&self, index: usize) -> LoupeResolution {
        let is_zoomed_in_on =
            index == self.browsing.cursor() && self.browsing.zoomed_level().is_some();
        match is_zoomed_in_on {
            true => self
                .detail_of_the_single_view()
                .map_or(LoupeResolution::Stage, LoupeResolution::Detail),
            false => LoupeResolution::Stage,
        }
    }

    pub(crate) fn every_loupe_image_holds_what_it_asked_for(&self) -> bool {
        self.loupe
            .images
            .values()
            .all(LoupeImage::holds_what_it_asked_for)
    }

    pub(crate) fn current_photo_holds_what_it_asked_for(&self) -> bool {
        self.loupe
            .images
            .get(&self.browsing.cursor())
            .is_some_and(LoupeImage::holds_what_it_asked_for)
    }

    fn marks_priority_of(&self, index: usize) -> Option<MarksPriority> {
        if !self.settings.general.show_focus_peaking {
            return None;
        }
        let priority = match (index == self.browsing.cursor(), self.browsing.is_compare()) {
            (true, _) => MarksPriority::UnderCursor,
            (false, true) => MarksPriority::OnScreen,
            (false, false) => MarksPriority::Prefetched,
        };
        Some(priority)
    }

    fn request_loupe_image(&mut self, index: usize, wanted: LoupeResolution) -> LoupeRequest {
        let marks = self.marks_priority_of(index);
        let is_missing = !self.loupe.images.contains_key(&index);
        let image = self
            .loupe
            .images
            .entry(index)
            .or_insert_with(|| LoupeImage {
                textures: LoupeTextures::default(),
                full_size: None,
                detail: None,
                resolution: wanted,
            });
        let needs_decoding = must_decode(
            image.resolution,
            wanted,
            image.textures.holds_the_screen_picture(),
        );
        image.change_resolution(wanted);
        LoupeRequest {
            index,
            textures: image.textures.clone(),
            resolution: image.resolution,
            is_new: is_missing || needs_decoding,
            marks,
        }
    }

    pub(super) fn release_loupe_window(&mut self) {
        self.loupe.images.clear();
        self.loader.want_loupe(&[]);
    }

    pub(super) fn record_detail(
        &mut self,
        index: usize,
        full_size: (u32, u32),
        bounds: PixelBounds,
    ) -> bool {
        let Some(image) = self.loupe.images.get_mut(&index) else {
            return false;
        };
        let decoded_for_dropped_textures = image.detail_requested().is_none()
            || image.textures.full.size() != (bounds.width, bounds.height);
        if decoded_for_dropped_textures {
            return false;
        }
        image.full_size = Some(full_size);
        image.detail = Some(bounds.as_region(full_size));
        self.browsing.remember_full_size(full_size);
        self.load_loupe_window();
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photorig_core::Action;
    use rune::Tx;

    use super::*;
    use crate::loader::tests::{synthetic_items, wait_until};
    use crate::loader::{Loader, SCREEN_EDGE};
    use crate::state::State;
    use crate::state::tests::five_column_state;
    use crate::synthetic;

    fn decoding_inline_on_photo(cursor: usize) -> State {
        let mut state = five_column_state(10);
        state.loader = Arc::new(Loader::new(synthetic_items(10), true));
        state.select(cursor);
        state
    }

    fn zoom_past_the_screen_picture(state: &mut State) {
        state.apply(Action::ZoomToggle, &mut Tx::default());
        record_what_the_loader_decoded(state);
        state.apply(Action::ZoomIn, &mut Tx::default());
        record_what_the_loader_decoded(state);
    }

    fn record_what_the_loader_decoded(state: &mut State) {
        while state.apply_loader_events(&mut Tx::default()) {}
    }

    fn held_in_full(state: &State) -> Vec<usize> {
        let mut held: Vec<usize> = (state.loupe.images.iter())
            .filter(|(_, image)| image.textures.full.size().0 > 0)
            .map(|(&index, _)| index)
            .collect();
        held.sort_unstable();
        held
    }

    fn every_held_photo_shows_a_picture(state: &State) -> bool {
        (state.loupe.images.values()).all(|image| image.textures.screen.size().0 > 0)
    }

    #[test]
    fn holds_the_neighbours_with_the_travel_direction_first() {
        let mut state = five_column_state(10);
        state.select(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        state.apply(Action::PrevImage, &mut Tx::default());

        assert_eq!(
            state.loupe.window(4, 10, state.browsing.travel()),
            [4, 3, 5]
        );
        let mut held: Vec<usize> = state.loupe.images.keys().copied().collect();
        held.sort_unstable();
        assert_eq!(held, [3, 4, 5]);
    }

    #[test]
    fn ignores_a_decode_that_finished_for_textures_it_no_longer_holds() {
        let mut state = five_column_state(3);
        state.loader = Arc::new(Loader::new(Vec::new().into(), true));
        state.apply(Action::OpenLoupe, &mut Tx::default());

        let bounds = PixelBounds {
            left: 0,
            top: 0,
            width: 600,
            height: 400,
        };

        let changed = state.record_detail(0, (6048, 4024), bounds);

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

    fn showing_the_small_preview_of_photo(cursor: usize) -> State {
        let mut state = five_column_state(10);
        state.loupe.prefetch = 0;
        state.loader.hold_loupe_renders();
        state.select(cursor);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        record_until(&mut state, "the small preview", |state| {
            state.loupe.images[&cursor].textures.screen.size() != (0, 0)
        });
        state
    }

    fn record_until(state: &mut State, what: &str, done: impl Fn(&State) -> bool) {
        wait_until(what, || {
            record_what_the_loader_decoded(state);
            done(state)
        });
    }

    fn shows_the_render(state: &State, index: usize) -> bool {
        state.loupe.images[&index].textures.screen.size().0 == SCREEN_EDGE
    }

    #[test]
    fn a_photo_left_behind_before_its_render_is_sharp_on_return() {
        let mut state = showing_the_small_preview_of_photo(5);
        assert!(!state.current_photo_holds_what_it_asked_for());

        state.select(0);
        state.loader.release_loupe_renders();
        state.select(5);

        record_until(&mut state, "the render of the photo returned to", |state| {
            shows_the_render(state, 5) && state.current_photo_holds_what_it_asked_for()
        });
    }

    #[test]
    fn zooming_in_while_only_the_small_preview_is_there_gets_the_detail() {
        let mut state = showing_the_small_preview_of_photo(5);

        state.apply(Action::ZoomToggle, &mut Tx::default());
        record_until(&mut state, "the size of the picture", |state| {
            state.loupe.images[&5].full_size.is_some()
        });
        state.apply(Action::ZoomIn, &mut Tx::default());

        record_until(&mut state, "the detail", |state| {
            held_in_full(state) == [5] && state.current_photo_holds_what_it_asked_for()
        });
        state.apply(Action::ZoomToggle, &mut Tx::default());
        state.loader.release_loupe_renders();
        record_until(&mut state, "the render", |state| shows_the_render(state, 5));
    }

    fn keep_every_loupe_worker_busy_with_other_photos(state: &State) {
        state.loader.hold_loupe_renders();
        let others: Vec<LoupeRequest> = [7, 8, 9]
            .map(|index| LoupeRequest {
                index,
                textures: LoupeTextures::default(),
                resolution: LoupeResolution::Stage,
                is_new: true,
                marks: None,
            })
            .into();
        state.loader.want_loupe(&others);
        wait_until("every loupe worker to be busy", || {
            (others.iter()).all(|request| request.textures.screen.size() != (0, 0))
        });
    }

    #[test]
    fn zooming_out_before_the_screen_picture_ever_arrived_asks_for_it_again() {
        let mut state = five_column_state(10);
        state.loupe.prefetch = 0;
        keep_every_loupe_worker_busy_with_other_photos(&state);
        state.select(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        state.loupe.images.get_mut(&5).unwrap().full_size = Some(synthetic::FULL_EDGES);
        state.apply(Action::ZoomToggle, &mut Tx::default());
        let loader = state.loader.clone();
        let zoomed_decodes = loader.hold_compare_and_zoom_decodes();
        loader.release_loupe_renders();
        wait_until("a worker to take the detail", || {
            loader.loupe_requests_not_started() == 0
        });

        state.apply(Action::ZoomToggle, &mut Tx::default());
        drop(zoomed_decodes);

        record_until(&mut state, "the screen picture", |state| {
            shows_the_render(state, 5) && state.current_photo_holds_what_it_asked_for()
        });
    }

    #[test]
    fn zooming_out_asks_for_the_screen_picture_only_when_none_is_there() {
        let detail = LoupeResolution::Detail(Region {
            left: 0.0,
            top: 0.0,
            right: 0.5,
            bottom: 0.5,
        });

        for fit in [LoupeResolution::Stage, LoupeResolution::Screen] {
            assert!(must_decode(detail, fit, false));
            assert!(!must_decode(detail, fit, true));
        }
    }

    #[test]
    fn at_fit_no_photo_is_held_at_full_resolution() {
        let mut state = decoding_inline_on_photo(5);

        state.apply(Action::OpenLoupe, &mut Tx::default());

        assert_eq!(held_in_full(&state), Vec::<usize>::new());
        assert!(every_held_photo_shows_a_picture(&state));
    }

    #[test]
    fn zoomed_past_the_screen_picture_only_the_shown_crop_is_held() {
        let mut state = decoding_inline_on_photo(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());

        zoom_past_the_screen_picture(&mut state);

        let (crop_width, crop_height) = state.loupe.images[&5].textures.full.size();
        let (full_width, full_height) = synthetic::FULL_EDGES;
        assert_eq!(held_in_full(&state), [5]);
        assert!(crop_width < full_width && crop_height < full_height);
        assert!(state.current_photo_holds_what_it_asked_for());
    }

    #[test]
    fn panning_a_crop_to_the_edge_decodes_a_crop_there() {
        let mut state = decoding_inline_on_photo(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        zoom_past_the_screen_picture(&mut state);
        let first = state.loupe.images[&5]
            .detail
            .expect("a crop after zooming in");

        state.pan_zoomed_picture([-10_000.0, -10_000.0], 1.0);
        record_what_the_loader_decoded(&mut state);

        let panned = state.loupe.images[&5].detail.expect("a crop after panning");
        assert_ne!(panned, first);
        assert_eq!((panned.right, panned.bottom), (1.0, 1.0));
    }

    #[test]
    fn a_crop_decoded_for_a_grown_stage_is_placed_before_anything_is_polled() {
        let mut state = decoding_inline_on_photo(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        zoom_past_the_screen_picture(&mut state);

        state.resize_stage([0.0, 0.0, 4000.0, 3000.0], &mut Tx::default());

        let image = &state.loupe.images[&5];
        let whole_picture = Region {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        };
        assert_eq!(image.textures.full.size(), synthetic::FULL_EDGES);
        assert_eq!(image.detail, Some(whole_picture));
    }

    #[test]
    fn zooming_back_to_fit_releases_the_crop() {
        let mut state = decoding_inline_on_photo(5);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        zoom_past_the_screen_picture(&mut state);

        state.apply(Action::ZoomToggle, &mut Tx::default());

        assert_eq!(held_in_full(&state), Vec::<usize>::new());
        assert!(every_held_photo_shows_a_picture(&state));
    }
}
