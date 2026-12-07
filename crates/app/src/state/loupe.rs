use std::collections::HashMap;

use rune::Pixels;

use super::{State, Zoom};
use crate::detail_region::{PixelBounds, Region};
use crate::loader::{LoupeRequest, LoupeResolution, LoupeTextures};

const FILMSTRIP_RETAINED_THUMBNAILS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Travel {
    Forward,
    Backward,
}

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
            LoupeResolution::Screen | LoupeResolution::Full => None,
        }
    }

    fn change_resolution(&mut self, wanted: LoupeResolution) {
        if must_release_full_pixels(self.resolution, wanted) {
            self.textures.full = Pixels::default();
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

pub(crate) struct Loupe {
    pub(crate) images: HashMap<usize, LoupeImage>,
    pub(crate) prefetch: usize,
    pub(crate) zoom: Zoom,
    travel: Travel,
}

impl Default for Loupe {
    fn default() -> Self {
        Self {
            images: HashMap::new(),
            prefetch: 1,
            zoom: Zoom::default(),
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
        if self.is_compare() {
            return self.pane_resolutions();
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

    fn request_loupe_image(&mut self, index: usize, wanted: LoupeResolution) -> LoupeRequest {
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
        let needs_decoding = image.resolution != wanted && wanted != LoupeResolution::Screen;
        image.change_resolution(wanted);
        LoupeRequest {
            index,
            textures: image.textures.clone(),
            resolution: image.resolution,
            is_new: is_missing || needs_decoding,
        }
    }

    pub(super) fn release_loupe_window(&mut self) {
        self.loupe.images.clear();
        self.loader.want_loupe(&[]);
    }

    pub(super) fn record_full_size(&mut self, index: usize, size: (u32, u32)) -> bool {
        let Some(image) = self.loupe.images.get_mut(&index) else {
            return false;
        };
        let decoded_for_dropped_textures = image.textures.full.size() != size;
        if decoded_for_dropped_textures {
            return false;
        }
        image.full_size = Some(size);
        self.loupe.zoom.remember_full_size(size);
        true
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
        self.loupe.zoom.remember_full_size(full_size);
        self.load_loupe_window();
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cull_core::Action;
    use rune::Tx;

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

        let changed = state.record_full_size(0, (6048, 4024));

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
}
