use super::State;
use super::zoom::{ZoomFrame, ZoomedDetail, scaled};
use crate::detail_region::{Region, shown_region};
use crate::loader::LoupeResolution;
use crate::zoom_geometry::picture_origin;

impl State {
    pub(super) fn zoomed_detail_of(&self, index: usize) -> Option<ZoomedDetail> {
        let image = self.loupe.images.get(&index)?;
        let quarters = self.photos.turns_of(index).clockwise_quarters();
        Some(ZoomedDetail {
            shown: image.detail?.shown(quarters),
            texture: image.textures.full.clone(),
        })
    }

    pub(super) fn pane_resolutions(&self) -> Vec<(usize, LoupeResolution)> {
        let frames = self.zoom_frames(self.window.display_scale());
        frames
            .iter()
            .enumerate()
            .map(|(position, frame)| {
                let resolution = match self.detail_to_hold(position, frame) {
                    Some(region) => LoupeResolution::Detail(region),
                    None => LoupeResolution::Screen,
                };
                (frame.index, resolution)
            })
            .collect()
    }

    pub(super) fn detail_of_the_single_view(&self) -> Option<Region> {
        let frame = self
            .zoom_frames(self.window.display_scale())
            .into_iter()
            .next()?;
        self.detail_to_hold(0, &frame)
    }

    fn detail_to_hold(&self, position: usize, frame: &ZoomFrame) -> Option<Region> {
        let level = self.browsing.zoomed_level()?;
        let spot = self.browsing.frame_spots().get(position).copied()?;
        let quarters = self.photos.turns_of(frame.index).clockwise_quarters();
        let shown = match frame.picture_at_actual_size {
            Some(picture) => {
                let size = scaled(picture, level);
                if !self.outgrows_the_screen_preview(frame.index, size, self.window.display_scale())
                {
                    return None;
                }
                let origin = picture_origin(spot, size, frame.viewport);
                shown_region(origin, size, frame.viewport)
            }
            None => Region::at(spot.0),
        };
        let wanted = shown.upright(quarters);
        let requested = self
            .loupe
            .images
            .get(&frame.index)
            .and_then(|image| image.detail_requested());
        match requested {
            Some(requested) if requested.contains(&wanted) => Some(requested),
            _ => Some(wanted.with_panning_margin()),
        }
    }

    pub(crate) fn every_pane_holds_the_detail_it_shows(&self) -> bool {
        self.pane_resolutions()
            .into_iter()
            .all(|(index, resolution)| match resolution {
                LoupeResolution::Detail(region) => self
                    .loupe
                    .images
                    .get(&index)
                    .and_then(|image| image.detail)
                    .is_some_and(|held| held.contains(&region)),
                LoupeResolution::Screen | LoupeResolution::Stage => false,
            })
    }
}
