use super::zoom::{ZoomFrame, ZoomedDetail, outgrows_the_screen_preview, scaled, zoom_frames};
use super::{Browsing, Loupe, Photos, PictureSources, State, ViewMode};
use crate::detail_region::{Region, shown_region};
use crate::loader::LoupeResolution;
use crate::zoom_geometry::picture_origin;

impl State {
    // A fitted crop learns what it needs as decodes arrive, the view is resized or it is changed.
    pub(crate) fn sharpen_the_crops_on_screen(&mut self) -> bool {
        if !self.shows_a_fitted_picture_large() {
            return false;
        }
        let display_scale = self.window.display_scale();
        let is_out_of_date =
            self.zoom_frames(display_scale)
                .iter()
                .enumerate()
                .any(|(position, frame)| {
                    let wanted = detail_to_hold(
                        &self.browsing,
                        &self.photos,
                        &self.loupe,
                        position,
                        frame,
                        display_scale,
                    );
                    let requested = detail_requested_of(&self.loupe, frame.index);
                    match wanted {
                        Some(wanted) => !requested.is_some_and(|held| held.contains(&wanted)),
                        None => requested.is_some(),
                    }
                });
        if is_out_of_date {
            self.load_loupe_window();
        }
        is_out_of_date
    }

    fn shows_a_fitted_picture_large(&self) -> bool {
        self.browsing.view_mode() != ViewMode::Grid && self.browsing.zoomed_level().is_none()
    }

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

pub(crate) fn zoomed_detail_of(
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
    if photos.has_no_full_picture(frame.index) {
        return None;
    }
    let Some(level) = browsing.zoomed_level() else {
        return detail_of_a_fitted_crop(photos, loupe, frame, display_scale);
    };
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
    let requested = detail_requested_of(loupe, frame.index);
    match requested {
        Some(requested) if requested.contains(&wanted) => Some(requested),
        _ => Some(wanted.with_panning_margin()),
    }
}

// A crop blown up past the screen picture's pixels is drawn from the file's own.
fn detail_of_a_fitted_crop(
    photos: &Photos,
    loupe: &Loupe,
    frame: &ZoomFrame,
    display_scale: f32,
) -> Option<Region> {
    let crop = frame.crop?;
    let image = loupe.images.get(&frame.index)?;
    let is_short_of_pixels = image.textures.holds_the_screen_picture()
        && outgrows_the_screen_preview(loupe, frame.index, crop.picture_size, display_scale);
    if !is_short_of_pixels {
        return None;
    }
    let quarters = photos.turns_of(frame.index).clockwise_quarters();
    let wanted = crop.part_of_picture_shown().upright(quarters);
    match detail_requested_of(loupe, frame.index) {
        Some(requested) if requested.contains(&wanted) => Some(requested),
        _ => Some(wanted),
    }
}

fn detail_requested_of(loupe: &Loupe, index: usize) -> Option<Region> {
    loupe
        .images
        .get(&index)
        .and_then(|image| image.detail_requested())
}
