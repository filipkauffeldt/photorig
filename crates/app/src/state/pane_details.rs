use super::zoom::{ZoomFrame, ZoomedDetail, outgrows_the_screen_preview, scaled, zoom_frames};
use super::{Browsing, Loupe, Photos, PictureSources, State};
use crate::detail_region::{Region, shown_region};
use crate::loader::LoupeResolution;
use crate::zoom_geometry::picture_origin;

impl State {
    pub(super) fn pane_resolutions(&self) -> Vec<(usize, LoupeResolution)> {
        pane_resolutions_in(
            &self.browsing,
            self.picture_sources(),
            self.window.stage_size(),
            self.window.display_scale(),
        )
    }

    pub(super) fn detail_of_the_single_view(&self) -> Option<Region> {
        let display_scale = self.window.display_scale();
        let frame = self.zoom_frames(display_scale).into_iter().next()?;
        detail_to_hold(
            &self.browsing,
            &self.photos,
            &self.loupe,
            0,
            &frame,
            display_scale,
        )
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

pub(super) fn zoomed_detail_of(
    photos: &Photos,
    loupe: &Loupe,
    index: usize,
) -> Option<ZoomedDetail> {
    let image = loupe.images.get(&index)?;
    let quarters = photos.turns_of(index).clockwise_quarters();
    Some(ZoomedDetail {
        shown: image.detail?.shown(quarters),
        texture: image.textures.full.clone(),
        marks: image.textures.detail_marks.over(&image.textures.full),
    })
}

fn pane_resolutions_in(
    browsing: &Browsing,
    pictures: PictureSources,
    stage_size: [f32; 2],
    display_scale: f32,
) -> Vec<(usize, LoupeResolution)> {
    let frames = zoom_frames(browsing, pictures, stage_size, display_scale);
    frames
        .iter()
        .enumerate()
        .map(|(position, frame)| {
            let resolution = match detail_to_hold(
                browsing,
                pictures.photos,
                pictures.loupe,
                position,
                frame,
                display_scale,
            ) {
                Some(region) => LoupeResolution::Detail(region),
                None => LoupeResolution::Screen,
            };
            (frame.index, resolution)
        })
        .collect()
}

fn detail_to_hold(
    browsing: &Browsing,
    photos: &Photos,
    loupe: &Loupe,
    position: usize,
    frame: &ZoomFrame,
    display_scale: f32,
) -> Option<Region> {
    let level = (browsing.zoomed_level()).filter(|_| !photos.has_no_full_picture(frame.index))?;
    let spot = browsing.frame_spots().get(position).copied()?;
    let quarters = photos.turns_of(frame.index).clockwise_quarters();
    let shown = match frame.picture_at_actual_size {
        Some(picture) => {
            let size = scaled(picture, level);
            if !outgrows_the_screen_preview(loupe, frame.index, size, display_scale) {
                return None;
            }
            let origin = picture_origin(spot, size, frame.viewport);
            shown_region(origin, size, frame.viewport)
        }
        None => Region::at(spot.0),
    };
    let wanted = shown.upright(quarters);
    let requested = loupe
        .images
        .get(&frame.index)
        .and_then(|image| image.detail_requested());
    match requested {
        Some(requested) if requested.contains(&wanted) => Some(requested),
        _ => Some(wanted.with_panning_margin()),
    }
}
