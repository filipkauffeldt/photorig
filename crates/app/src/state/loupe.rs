use std::collections::HashMap;

use rune::Tx;

use super::{State, ViewMode};
use crate::loader::{LoupeEvent, LoupeRequest, LoupeTextures};

const FILMSTRIP_RETAINED_THUMBNAILS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Travel {
    Forward,
    Backward,
}

pub(crate) struct LoupeImage {
    pub(crate) textures: LoupeTextures,
    pub(crate) full_size: Option<(u32, u32)>,
}

pub(crate) struct Loupe {
    pub(crate) images: HashMap<usize, LoupeImage>,
    pub(crate) prefetch: usize,
    travel: Travel,
}

impl Default for Loupe {
    fn default() -> Self {
        Self {
            images: HashMap::new(),
            prefetch: 1,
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

    fn window(&self, cursor: usize, image_count: usize) -> Vec<usize> {
        let ahead: isize = match self.travel {
            Travel::Forward => 1,
            Travel::Backward => -1,
        };
        let neighbour = |distance: usize, direction: isize| {
            cursor
                .checked_add_signed(distance as isize * direction)
                .filter(|&index| index < image_count)
        };
        let mut window = vec![cursor];
        for distance in 1..=self.prefetch {
            window.extend(neighbour(distance, ahead));
            window.extend(neighbour(distance, -ahead));
        }
        window
    }
}

impl State {
    pub(super) fn load_loupe_window(&mut self) {
        self.thumbnails.retain_around(
            self.cursor..self.cursor + 1,
            FILMSTRIP_RETAINED_THUMBNAILS,
            &self.loader,
        );
        let window = self.loupe.window(self.cursor, self.image_count());
        self.loupe.images.retain(|index, _| window.contains(index));
        let requests: Vec<LoupeRequest> = window
            .iter()
            .map(|&index| self.request_loupe_image(index))
            .collect();
        self.loader.want_loupe(&requests);
    }

    fn request_loupe_image(&mut self, index: usize) -> LoupeRequest {
        let is_new = !self.loupe.images.contains_key(&index);
        let image = self
            .loupe
            .images
            .entry(index)
            .or_insert_with(|| LoupeImage {
                textures: LoupeTextures::default(),
                full_size: None,
            });
        LoupeRequest {
            index,
            textures: image.textures.clone(),
            is_new,
        }
    }

    pub(super) fn release_loupe_window(&mut self) {
        self.loupe.images.clear();
        self.loader.want_loupe(&[]);
    }

    pub(crate) fn set_zoom(&mut self, zoomed: bool, transaction: &mut Tx) {
        self.view_mode = ViewMode::Single { zoomed };
        if zoomed {
            self.scroll_zoom_to_center(transaction);
        }
    }

    fn scroll_zoom_to_center(&self, transaction: &mut Tx) {
        let full_size = self
            .loupe
            .images
            .get(&self.cursor)
            .and_then(|image| image.full_size);
        let Some((width, height)) = full_size else {
            return;
        };
        let scale = transaction.scale().max(1.0);
        let centered = |image_side: u32, stage_side: f32| {
            ((image_side as f32 / scale - stage_side) / 2.0).max(0.0)
        };
        transaction.scroll_to_instant(
            "zoom",
            centered(width, self.stage_size[0]),
            centered(height, self.stage_size[1]),
        );
    }

    pub(crate) fn apply_loader_events(&mut self, transaction: &mut Tx) -> bool {
        let mut view_changed = false;
        for event in self.loader.take_events() {
            match event {
                LoupeEvent::FullDecoded {
                    index,
                    width,
                    height,
                } => view_changed |= self.record_full_size(index, (width, height), transaction),
                LoupeEvent::Failed { index, reason } => {
                    eprintln!("loupe {}: {reason}", self.image_name(index));
                }
            }
        }
        view_changed
    }

    fn record_full_size(&mut self, index: usize, size: (u32, u32), transaction: &mut Tx) -> bool {
        let Some(image) = self.loupe.images.get_mut(&index) else {
            return false;
        };
        let decoded_for_dropped_textures = image.textures.full.size() != size;
        if decoded_for_dropped_textures {
            return false;
        }
        image.full_size = Some(size);
        if index == self.cursor && self.view_mode == (ViewMode::Single { zoomed: true }) {
            self.scroll_zoom_to_center(transaction);
        }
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
}
