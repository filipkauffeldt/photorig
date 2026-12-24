use rune::{Drag, MagnifyEvent, Phase, Pixels, Tx, WheelEvent};

use super::compare::compare_pane_size_in;
use super::pane_details::zoomed_detail_of;
use super::{Browsing, Loupe, Photos, PictureSources, State, ViewMode};
use crate::crop_geometry::FramedCrop;
use crate::detail_region::Region;
use crate::zoom_geometry::{
    Spot, Viewport, fit_level, fitted_area, picture_origin, spot_after_pan, spot_keeping_anchor,
    spot_with_point_at,
};

const ZOOM_STEPS: [f32; 8] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 2.0, 3.0, 4.0];
const MOST_ZOOM: f32 = 4.0;
pub(super) const ACTUAL_SIZE: f32 = 1.0;
const SAME_ZOOM: f32 = 0.001;
const WHEEL_NOTCH_FACTOR: f32 = 1.2;
const WHEEL_POINTS_PER_E_FOLD: f32 = 200.0;
const SMALLEST_PINCH_FACTOR: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoomStep {
    In,
    Out,
}

pub(crate) struct ZoomedPicture {
    pub(crate) origin: [f32; 2],
    pub(crate) size: [f32; 2],
    pub(crate) texture: Pixels,
    pub(crate) marks: Option<Pixels>,
    pub(crate) detail: Option<ZoomedDetail>,
}

pub(crate) struct ZoomedDetail {
    pub(crate) shown: Region,
    pub(crate) texture: Pixels,
    pub(crate) marks: Option<Pixels>,
}

fn next_zoom_step(current: Option<f32>, fit: f32, step: ZoomStep) -> Option<f32> {
    match step {
        ZoomStep::In => {
            let from = current.unwrap_or(fit);
            ZOOM_STEPS
                .into_iter()
                .find(|&level| level > from + SAME_ZOOM)
                .or(current)
        }
        ZoomStep::Out => {
            let from = current?;
            ZOOM_STEPS
                .into_iter()
                .rev()
                .find(|&level| level < from - SAME_ZOOM && level > fit + SAME_ZOOM)
        }
    }
}

fn scaled_zoom(current: Option<f32>, fit: f32, factor: f32) -> Option<f32> {
    let from = current.unwrap_or(fit);
    let wanted = (from * factor).min(MOST_ZOOM.max(from));
    let falls_back_to_fit = factor < 1.0 && wanted <= fit * (1.0 + SAME_ZOOM);
    let never_left_fit = current.is_none() && wanted <= fit;
    (!falls_back_to_fit && !never_left_fit).then_some(wanted)
}

fn wheel_zoom_factor(wheel: &WheelEvent) -> f32 {
    let travel = match wheel.dy == 0.0 {
        true => wheel.dx,
        false => wheel.dy,
    };
    match wheel.notch && travel != 0.0 {
        true => WHEEL_NOTCH_FACTOR.powf(travel.signum()),
        false => (travel / WHEEL_POINTS_PER_E_FOLD).exp(),
    }
}

fn full_size_shaped_like((width, height): (u32, u32), reference: (u32, u32)) -> (u32, u32) {
    let long_edge = reference.0.max(reference.1);
    let short_edge = |long: u32, short: u32| {
        (u64::from(long_edge) * u64::from(short) / u64::from(long.max(1))) as u32
    };
    match width >= height {
        true => (long_edge, short_edge(width, height)),
        false => (short_edge(height, width), long_edge),
    }
}

fn is_decoded(texture: &Pixels) -> bool {
    texture.size().0 > 0
}

fn long_edge(texture: &Pixels) -> u32 {
    texture.size().0.max(texture.size().1)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ZoomFrame {
    pub(super) index: usize,
    pub(super) viewport: Viewport,
    pub(super) picture_at_actual_size: Option<[f32; 2]>,
    pub(super) crop: Option<FramedCrop>,
}

impl ZoomFrame {
    // The level the picture is drawn at while fitted, which a shown crop makes larger.
    fn level_at_fit(&self) -> Option<f32> {
        let picture = self.picture_at_actual_size?;
        Some(match self.crop {
            Some(crop) => crop.picture_size[0] / picture[0],
            None => fit_level(picture, self.viewport),
        })
    }
}

fn asks_to_zoom(wheel: &WheelEvent) -> bool {
    wheel.mods.cmd || wheel.mods.ctrl
}

impl State {
    pub(crate) fn resize_stage(&mut self, [_, _, width, height]: [f32; 4], transaction: &mut Tx) {
        self.window.resize_stage(width, height);
        if self.browsing.zoomed_level().is_none() {
            return;
        }
        self.load_loupe_window();
        // A snapshot is drawn after layout with nothing polled, so inline decodes report here.
        if self.loader.decodes_inline() {
            self.apply_loader_events(transaction);
        }
    }

    pub(super) fn toggle_zoom(&mut self, display_scale: f32) {
        match self.browsing.zoomed_level() {
            Some(_) => self.zoom_to_fit(),
            None => self.zoom_to_actual_size(display_scale),
        }
    }

    pub(super) fn zoom_to_fit(&mut self) {
        self.show_zoom(None);
    }

    pub(super) fn zoom_to_actual_size(&mut self, display_scale: f32) {
        self.zoom_by_key(Some(ACTUAL_SIZE), display_scale);
    }

    pub(super) fn step_zoom(&mut self, step: ZoomStep, display_scale: f32) {
        let Some(fit) = self.fit_zoom(display_scale) else {
            return;
        };
        let target = next_zoom_step(self.browsing.zoomed_level(), fit, step);
        self.zoom_by_key(target, display_scale);
    }

    pub(crate) fn wheel_over_stage(&mut self, wheel: WheelEvent, transaction: &mut Tx) -> bool {
        if !self.browsing.is_single_view() {
            return false;
        }
        let zooms = asks_to_zoom(&wheel);
        let pans = self.browsing.zoomed_level().is_some() && !wheel.notch;
        if !zooms && !pans {
            return self.wheel_through_photos(wheel, transaction);
        }
        transaction.instant();
        let display_scale = transaction.scale();
        match zooms {
            true => {
                self.zoom_by_factor(wheel_zoom_factor(&wheel), [wheel.x, wheel.y], display_scale)
            }
            false => self.pan_zoomed_picture([wheel.dx, wheel.dy], display_scale),
        }
        true
    }

    pub(crate) fn wheel_over_compare(&mut self, wheel: WheelEvent, transaction: &mut Tx) -> bool {
        let pans = self.browsing.zoomed_level().is_some() && !wheel.notch && !asks_to_zoom(&wheel);
        if pans {
            transaction.instant();
            self.pan_zoomed_picture([wheel.dx, wheel.dy], transaction.scale());
        }
        pans
    }

    pub(crate) fn magnify_stage(&mut self, pinch: MagnifyEvent, transaction: &mut Tx) -> bool {
        if !self.browsing.is_single_view() {
            return false;
        }
        transaction.instant();
        let factor = (1.0 + pinch.delta).max(SMALLEST_PINCH_FACTOR);
        self.zoom_by_factor(factor, [pinch.x, pinch.y], transaction.scale());
        true
    }

    pub(crate) fn double_click_stage(&mut self, transaction: &mut Tx) {
        if let Some(press) = transaction.press_point() {
            self.toggle_zoom_around([press.x, press.y], transaction);
        }
    }

    pub(crate) fn double_click_fitted_picture(&mut self, transaction: &mut Tx) {
        if let Some(press) = transaction.press_point() {
            let [left, top] = fitted_area(self.window.stage_size()).origin;
            self.toggle_zoom_around([left + press.x, top + press.y], transaction);
        }
    }

    pub(crate) fn double_tap_stage(&mut self, x: f32, y: f32, transaction: &mut Tx) -> bool {
        if !self.browsing.is_single_view() {
            return false;
        }
        self.toggle_zoom_around([x, y], transaction);
        true
    }

    fn toggle_zoom_around(&mut self, anchor: [f32; 2], transaction: &mut Tx) {
        transaction.instant();
        match self.browsing.zoomed_level() {
            Some(_) => self.zoom_to_fit(),
            None => self.zoom_from_fit_to_actual_size_around(anchor, transaction.scale()),
        }
    }

    fn zoom_from_fit_to_actual_size_around(&mut self, anchor: [f32; 2], display_scale: f32) {
        self.browsing.aim_zoom_at_the_middle();
        self.zoom_about(Some(ACTUAL_SIZE), |_| anchor, display_scale);
    }

    pub(crate) fn drag_zoomed_picture(&mut self, drag: &mut Drag, transaction: &mut Tx) {
        match drag.phase {
            Phase::Down => self.browsing.grab_zoomed_picture(),
            Phase::Move => self.pan_by_new_drag_travel([drag.dx, drag.dy], transaction.scale()),
            Phase::Up => self.browsing.release_zoomed_picture(),
        }
    }

    pub(crate) fn zoomed_picture(&self, display_scale: f32) -> Option<ZoomedPicture> {
        self.zoomed_pane_picture(0, display_scale)
    }

    pub(crate) fn zoomed_pane_picture(
        &self,
        position: usize,
        display_scale: f32,
    ) -> Option<ZoomedPicture> {
        zoomed_frame(
            &self.browsing,
            self.picture_sources(),
            self.window.stage_size(),
            position,
            display_scale,
        )
    }

    fn zoom_by_key(&mut self, target: Option<f32>, display_scale: f32) {
        match self.browsing.zoomed_level() {
            Some(_) => self.zoom_about(target, Viewport::middle, display_scale),
            None => {
                self.open_each_frame_on_its_focus_point();
                self.show_zoom(target);
            }
        }
    }

    fn zoom_by_factor(&mut self, factor: f32, anchor: [f32; 2], display_scale: f32) {
        let Some(fit) = self.fit_zoom(display_scale) else {
            return;
        };
        if self.browsing.zoomed_level().is_none() {
            self.browsing.aim_zoom_at_the_middle();
        }
        let target = scaled_zoom(self.browsing.zoomed_level(), fit, factor);
        self.zoom_about(target, |_| anchor, display_scale);
    }

    fn zoom_about(
        &mut self,
        target: Option<f32>,
        anchor_in: impl Fn(&Viewport) -> [f32; 2],
        display_scale: f32,
    ) {
        if let Some(to) = target {
            let shown_level = self.browsing.zoomed_level();
            self.move_each_spot(display_scale, |spot, picture, frame| {
                let viewport = frame.viewport;
                let anchor = anchor_in(&viewport);
                let larger = scaled(picture, to);
                match (shown_level, frame.crop) {
                    (None, Some(crop)) => {
                        let point = crop.picture_point_at(anchor);
                        spot_with_point_at(spot, point, anchor, larger, viewport)
                    }
                    _ => {
                        let from = shown_level.unwrap_or_else(|| fit_level(picture, viewport));
                        let shown = scaled(picture, from);
                        spot_keeping_anchor(spot, anchor, shown, larger, viewport)
                    }
                }
            });
        }
        self.show_zoom(target);
    }

    fn show_zoom(&mut self, target: Option<f32>) {
        self.browsing.show_zoom(target);
        if self.browsing.view_mode() != ViewMode::Grid {
            self.load_loupe_window();
        }
    }

    fn pan_by_new_drag_travel(&mut self, travel: [f32; 2], display_scale: f32) {
        if let Some(new_travel) = self.browsing.take_new_drag_travel(travel) {
            self.pan_zoomed_picture(new_travel, display_scale);
        }
    }

    pub(super) fn pan_zoomed_picture(&mut self, travel: [f32; 2], display_scale: f32) {
        let Some(level) = self.browsing.zoomed_level() else {
            return;
        };
        self.move_each_spot(display_scale, |spot, picture, frame| {
            spot_after_pan(spot, travel, scaled(picture, level), frame.viewport)
        });
        self.load_loupe_window();
    }

    fn move_each_spot(
        &mut self,
        display_scale: f32,
        moved: impl Fn(Spot, [f32; 2], &ZoomFrame) -> Spot,
    ) {
        let frames = self.zoom_frames(display_scale);
        self.browsing.move_each_spot(&frames, moved);
    }

    pub(super) fn zoom_frames(&self, display_scale: f32) -> Vec<ZoomFrame> {
        zoom_frames(
            &self.browsing,
            self.picture_sources(),
            self.window.stage_size(),
            display_scale,
        )
    }

    // Without a focus point, the middle of what is shown.
    fn open_each_frame_on_its_focus_point(&mut self) {
        let frames = self.zoom_frames(self.window.display_scale());
        let middle_of_the_crop = |index: usize| {
            let frame = frames.iter().find(|frame| frame.index == index)?;
            frame.crop.map(|crop| Spot(crop.middle()))
        };
        self.browsing.aim_each_frame_at(|index| {
            focus_spot(&self.photos, index).or_else(|| middle_of_the_crop(index))
        });
    }

    fn fit_zoom(&self, display_scale: f32) -> Option<f32> {
        let active = self
            .zoom_frames(display_scale)
            .into_iter()
            .find(|frame| frame.index == self.browsing.cursor())?;
        active.level_at_fit()
    }
}

fn zoomed_frame(
    browsing: &Browsing,
    pictures: PictureSources,
    stage_size: [f32; 2],
    position: usize,
    display_scale: f32,
) -> Option<ZoomedPicture> {
    let level = browsing.zoomed_level()?;
    let frame = zoom_frames(browsing, pictures, stage_size, display_scale)
        .into_iter()
        .nth(position)
        .filter(|frame| !pictures.photos.has_no_full_picture(frame.index))?;
    let spot = browsing.frame_spots().get(position).copied()?;
    let size = scaled(frame.picture_at_actual_size?, level);
    let image = pictures.loupe.images.get(&frame.index)?;
    Some(ZoomedPicture {
        origin: picture_origin(spot, size, frame.viewport),
        size,
        texture: image.textures.screen.clone(),
        // Past the screen picture's size its marks would be magnified, not those of the pixels.
        marks: (image.detail_requested().is_none())
            .then(|| image.textures.screen_marks.over(&image.textures.screen))
            .flatten(),
        detail: zoomed_detail_of(pictures.photos, pictures.loupe, frame.index),
    })
}

pub(super) fn zoom_frames(
    browsing: &Browsing,
    pictures: PictureSources,
    stage_size: [f32; 2],
    display_scale: f32,
) -> Vec<ZoomFrame> {
    let frame = |index: usize, viewport: Viewport| ZoomFrame {
        index,
        viewport,
        picture_at_actual_size: picture_at_actual_size(
            pictures,
            browsing.latest_full_size(),
            index,
            display_scale,
        ),
        crop: pictures.framed_crop_of(index, viewport.fitted()),
    };
    match browsing.view_mode() {
        ViewMode::Compare { .. } => {
            let pane_count = browsing.compare_panes().len();
            let viewport = Viewport::pane(compare_pane_size_in(stage_size, pane_count));
            browsing
                .compare_panes()
                .iter()
                .map(|&index| frame(index, viewport))
                .collect()
        }
        ViewMode::Grid | ViewMode::Single { .. } => {
            vec![frame(browsing.cursor(), Viewport::stage(stage_size))]
        }
    }
}

pub(super) fn outgrows_the_screen_preview(
    loupe: &Loupe,
    index: usize,
    size: [f32; 2],
    display_scale: f32,
) -> bool {
    let on_screen_long_edge = size[0].max(size[1]) * display_scale.max(1.0);
    let screen_long_edge = loupe
        .images
        .get(&index)
        .map_or(0, |image| long_edge(&image.textures.screen));
    on_screen_long_edge > screen_long_edge as f32
}

fn picture_at_actual_size(
    pictures: PictureSources,
    latest_full_size: Option<(u32, u32)>,
    index: usize,
    display_scale: f32,
) -> Option<[f32; 2]> {
    let (width, height) = full_size_or_expected(pictures, latest_full_size, index)?;
    let points = |pixels: u32| pixels as f32 / display_scale.max(1.0);
    match pictures.photos.turns_of(index).swaps_sides() {
        true => Some([points(height), points(width)]),
        false => Some([points(width), points(height)]),
    }
}

fn full_size_or_expected(
    pictures: PictureSources,
    latest_full_size: Option<(u32, u32)>,
    index: usize,
) -> Option<(u32, u32)> {
    let image = pictures.loupe.images.get(&index)?;
    image.full_size.or_else(|| {
        let preview = [
            Some(image.textures.screen.clone()),
            pictures.thumbnails.peek(index),
        ]
        .into_iter()
        .flatten()
        .find(is_decoded)?;
        let reference = pictures
            .photos
            .recorded_size_of(index)
            .or(latest_full_size)?;
        Some(full_size_shaped_like(preview.size(), reference))
    })
}

pub(super) fn scaled([width, height]: [f32; 2], level: f32) -> [f32; 2] {
    [width * level, height * level]
}

fn focus_spot(photos: &Photos, index: usize) -> Option<Spot> {
    photos
        .focus_center_in_picture_of(index, 1.0, 1.0)
        .map(|(across, down)| Spot([across, down]))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photorig_core::Action;

    use super::*;
    use crate::loader::Loader;
    use crate::state::tests::five_column_state;

    const FIT: f32 = 0.18;

    #[test]
    fn zoom_steps_do_nothing_while_the_size_of_the_picture_is_unknown() {
        let mut state = five_column_state(3);
        state.loader = Arc::new(Loader::new(Vec::new().into(), true));
        state.apply(Action::OpenLoupe, &mut Tx::default());

        state.apply(Action::ZoomIn, &mut Tx::default());
        assert_eq!(state.browsing.zoomed_level(), None);
        state.apply(Action::ZoomActualSize, &mut Tx::default());
        state.apply(Action::ZoomOut, &mut Tx::default());

        assert_eq!(state.browsing.zoomed_level(), Some(ACTUAL_SIZE));
    }

    #[test]
    fn zoom_steps_climb_from_fit_and_fall_back_to_it() {
        assert_eq!(next_zoom_step(None, FIT, ZoomStep::In), Some(0.25));
        assert_eq!(next_zoom_step(Some(1.0), FIT, ZoomStep::In), Some(2.0));
        assert_eq!(next_zoom_step(Some(4.0), FIT, ZoomStep::In), Some(4.0));
        assert_eq!(
            next_zoom_step(Some(0.5), FIT, ZoomStep::Out),
            Some(1.0 / 3.0)
        );
        assert_eq!(next_zoom_step(Some(0.25), FIT, ZoomStep::Out), None);
        assert_eq!(next_zoom_step(None, FIT, ZoomStep::Out), None);
    }

    #[test]
    fn a_step_from_between_two_levels_lands_on_the_nearer_one_in_that_direction() {
        assert_eq!(next_zoom_step(Some(0.8), FIT, ZoomStep::In), Some(1.0));
        assert_eq!(
            next_zoom_step(Some(0.8), FIT, ZoomStep::Out),
            Some(2.0 / 3.0)
        );
    }

    #[test]
    fn continuous_zoom_stops_at_four_times_and_falls_back_to_fit() {
        assert_eq!(scaled_zoom(None, FIT, 1.5), Some(FIT * 1.5));
        assert_eq!(scaled_zoom(Some(3.5), FIT, 1.5), Some(4.0));
        assert_eq!(scaled_zoom(Some(0.2), FIT, 0.5), None);
        assert_eq!(scaled_zoom(None, FIT, 0.9), None);
    }

    #[test]
    fn a_pinch_too_small_to_see_still_leaves_fit() {
        assert!(scaled_zoom(None, FIT, 1.0002).is_some());
    }

    #[test]
    fn a_photo_smaller_than_the_stage_zooms_out_from_actual_size_to_fit() {
        assert_eq!(scaled_zoom(Some(1.0), 2.5, 0.9), None);
        assert_eq!(scaled_zoom(Some(1.0), 2.5, 1.2), Some(1.2));
        assert_eq!(scaled_zoom(None, 6.0, 1.2), None);
    }

    #[test]
    fn a_photo_not_yet_decoded_is_expected_to_be_as_large_as_the_last_one() {
        assert_eq!(
            full_size_shaped_like((1620, 1080), (6000, 4000)),
            (6000, 4000)
        );
        assert_eq!(
            full_size_shaped_like((1080, 1620), (6000, 4000)),
            (4000, 6000)
        );
    }
}
