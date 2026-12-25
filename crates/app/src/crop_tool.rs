use photorig_core::{ImageId, Orientation};
use photorig_meta::Crop;
use rune::{Drag, Phase, TextEdit};
use rune_kit::NumberFieldState;

use crate::crop_frame::{
    Frame, MOST_STRAIGHTENING_DEGREES, Picture, Side, crop_of, drawn, fitted, frame_of, is_whole,
    moved, resized, shaped,
};
use crate::crop_geometry::{rotated, sensor_size};
use crate::crop_shape::{CropShape, CustomRatio, LastShape, SAME_RATIO_WITHIN};
use crate::settings::CropSettings;
use crate::stop_geometry::Arrow;
use crate::zoom_geometry::Area;

pub(crate) const ANGLE_STEPS_PER_DEGREE: f32 = 10.0;

// A click which wobbles by less draws no frame.
const DRAWS_FROM_POINTS: f32 = 4.0;
const SAME_EDGE_WITHIN: f32 = 1e-5;
const SAME_ANGLE_WITHIN: f32 = 1e-3;

// Of the picture's long edge, for one press of an arrow key.
const NUDGE_OF_THE_LONG_EDGE: f32 = 0.005;

#[derive(Debug)]
pub(crate) struct RatioEntry {
    pub(crate) text: TextEdit,
    pub(crate) was_refused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grip {
    Move,
    Side(Side),
    Turn(Side),
}

#[derive(Debug, Clone, Copy)]
struct Setting {
    wanted: Frame,
    base: Frame,
    turn: f32,
    touched: bool,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    grip: Grip,
    before: Setting,
    swapped_before: bool,
    draws: bool,
    frame: Frame,
    pivot: [f32; 2],
    turning_zone_origin: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OnStage {
    pub(crate) points_per_pixel: f32,
    pub(crate) picture_origin: [f32; 2],
    pub(crate) picture_size: [f32; 2],
    pub(crate) frame_origin: [f32; 2],
    pub(crate) frame_size: [f32; 2],
}

impl OnStage {
    pub(crate) fn origin_of_what_lies_beyond(&self, side: Side) -> [f32; 2] {
        let ([left, top], [width, height]) = (self.frame_origin, self.frame_size);
        [(side.across, left, width), (side.down, top, height)].map(|(side, start, length)| {
            match side {
                -1 => 0.0,
                1 => start + length,
                _ => start,
            }
        })
    }
}

#[derive(Debug)]
pub(crate) struct CropTool {
    pub(crate) photo: ImageId,
    pub(crate) picture: Picture,
    orientation: Orientation,
    shape: CropShape,
    swapped: bool,
    setting: Setting,
    opened_with: Option<Crop>,
    press: Option<Press>,
    pub(crate) angle_is_sliding: bool,
    pub(crate) angle_field: NumberFieldState,
    pub(crate) shape_menu_is_open: bool,
    pub(crate) ratio_entry: Option<RatioEntry>,
}

impl CropTool {
    pub(crate) fn new(
        photo: ImageId,
        picture: Picture,
        orientation: Orientation,
        crop: Option<Crop>,
        last: LastShape,
        saved: &[CustomRatio],
    ) -> Self {
        let existing = crop.and_then(|crop| frame_of(crop, orientation, picture));
        let (shape, swapped) = existing.map_or((last.shape, last.swapped), |(frame, _)| {
            CropShape::matching(frame, picture, saved)
        });
        let (frame, turn) = existing.unwrap_or((Frame::whole(picture), 0.0));
        Self {
            photo,
            picture,
            orientation,
            shape,
            swapped,
            setting: Setting {
                wanted: frame,
                base: frame,
                turn,
                touched: false,
            },
            opened_with: crop,
            press: None,
            angle_is_sliding: false,
            angle_field: NumberFieldState::new(Some(f64::from(turn))),
            shape_menu_is_open: false,
            ratio_entry: None,
        }
    }

    pub(crate) fn frame(&self) -> Frame {
        fitted(self.setting.wanted, self.picture, self.setting.turn)
    }

    pub(crate) fn turn(&self) -> f32 {
        self.setting.turn
    }

    pub(crate) fn shape(&self) -> CropShape {
        self.shape
    }

    pub(crate) fn shape_to_start_the_next_with(&self) -> LastShape {
        LastShape {
            shape: self.shape,
            swapped: self.swapped,
        }
    }

    pub(crate) fn is_being_dragged(&self) -> bool {
        self.press.is_some() || self.angle_is_sliding
    }

    pub(crate) fn cut_size(&self) -> [u32; 2] {
        self.frame()
            .half
            .map(|half| (half * 2.0).round().max(1.0) as u32)
    }

    pub(crate) fn changed_crop(&self) -> Option<Option<Crop>> {
        if !self.setting.touched {
            return None;
        }
        let crop = crop_of(
            self.frame(),
            self.setting.turn,
            self.orientation,
            self.picture,
        );
        (!are_the_same(crop, self.opened_with)).then_some(crop)
    }

    pub(crate) fn drawn_crop(&self) -> Option<Crop> {
        self.changed_crop().unwrap_or(self.opened_with)
    }

    pub(crate) fn stored_size(&self) -> (u32, u32) {
        let Picture { width, height } = self.picture;
        let (width, height) = sensor_size(self.orientation, width, height);
        (width as u32, height as u32)
    }

    pub(crate) fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub(crate) fn lay(&mut self, crop: Crop, saved: &[CustomRatio]) {
        let Some((frame, turn)) = frame_of(crop, self.orientation, self.picture) else {
            return;
        };
        (self.shape, self.swapped) = CropShape::matching(frame, self.picture, saved);
        self.setting = Setting {
            wanted: frame,
            base: frame,
            turn,
            touched: true,
        };
    }

    pub(crate) fn pick(&mut self, shape: CropShape) {
        if let CropShape::Custom(_) = shape {
            self.swapped = false;
        }
        self.shape = shape;
        self.cut_the_shape_from_the_base();
    }

    pub(crate) fn pick_typed(
        &mut self,
        typed: CustomRatio,
        saved: &[CustomRatio],
    ) -> Option<CustomRatio> {
        if let Some(named) = typed.named_shape() {
            let typed_upright = typed.is_upright();
            self.swapped = typed_upright != (self.picture.height > self.picture.width);
            self.pick(named);
            return None;
        }
        let listed = saved
            .iter()
            .find(|saved| saved.is_as_wide_as(typed) || saved.is_as_wide_as(typed.turned()));
        let Some(&listed) = listed else {
            self.pick(CropShape::Custom(typed));
            return Some(typed);
        };
        self.pick(CropShape::Custom(listed));
        if !listed.is_as_wide_as(typed) {
            self.swap();
        }
        None
    }

    pub(crate) fn draws(&self) -> bool {
        self.setting.turn == 0.0 && is_whole(self.frame(), self.picture)
    }

    pub(crate) fn forget_the_shape(&mut self) {
        self.shape = CropShape::Free;
        self.swapped = false;
    }

    pub(crate) fn swap(&mut self) {
        self.swapped = !self.swapped;
        match self.shape {
            CropShape::Free => {
                let swap = |frame: Frame| Frame {
                    half: [frame.half[1], frame.half[0]],
                    ..frame
                };
                self.setting.wanted = swap(self.frame());
                self.setting.base = swap(self.setting.base);
                self.setting.touched = true;
            }
            _ => self.cut_the_shape_from_the_base(),
        }
    }

    fn cut_the_shape_from_the_base(&mut self) {
        let Some(ratio) = self.shape.ratio(self.swapped, self.picture) else {
            return;
        };
        self.setting.wanted = shaped(self.setting.base, ratio);
        self.setting.touched = true;
    }

    pub(crate) fn reset(&mut self) {
        let whole = Frame::whole(self.picture);
        self.setting = Setting {
            wanted: whole,
            base: whole,
            turn: 0.0,
            touched: true,
        };
    }

    pub(crate) fn straighten(&mut self, degrees: f32) {
        let turn = in_steps(degrees);
        if turn != self.setting.turn {
            self.setting.turn = turn;
            self.setting.touched = true;
        }
    }

    pub(crate) fn nudge(&mut self, arrow: Arrow, by_one_pixel: bool) {
        let step = match by_one_pixel {
            true => 1.0,
            false => self.picture.width.max(self.picture.height) * NUDGE_OF_THE_LONG_EDGE,
        };
        let [right, down] = match arrow {
            Arrow::Left => [-step, 0.0],
            Arrow::Right => [step, 0.0],
            Arrow::Up => [0.0, -step],
            Arrow::Down => [0.0, step],
        };
        let frame = self.frame();
        let nudged = moved(frame, self.picture, self.setting.turn, [right, down]);
        if nudged != frame {
            self.keep_moved(nudged);
        }
    }

    pub(crate) fn slide_angle(&mut self, degrees: f32, is_sliding: bool) {
        self.straighten(degrees);
        self.angle_is_sliding = is_sliding;
    }

    pub(crate) fn toggle_shape_menu(&mut self) {
        self.shape_menu_is_open = !self.shape_menu_is_open;
    }

    pub(crate) fn close_shape_menu(&mut self) {
        self.shape_menu_is_open = false;
    }

    pub(crate) fn start_typing_a_ratio(&mut self) {
        self.shape_menu_is_open = false;
        self.ratio_entry = Some(RatioEntry {
            text: TextEdit::new(""),
            was_refused: false,
        });
    }

    pub(crate) fn ratio_text_mut(&mut self) -> Option<&mut TextEdit> {
        Some(&mut self.ratio_entry.as_mut()?.text)
    }

    pub(crate) fn note_typing_of_the_ratio(&mut self) {
        if let Some(entry) = &mut self.ratio_entry {
            entry.was_refused = false;
        }
    }

    pub(crate) fn stop_typing_a_ratio(&mut self) {
        self.ratio_entry = None;
    }

    pub(crate) fn choose_shape(&mut self, shape: CropShape) {
        self.pick(shape);
        self.close_shape_menu();
    }

    pub(crate) fn choose_typed_ratio(&mut self, settings: &mut CropSettings) -> bool {
        let Some(entry) = &mut self.ratio_entry else {
            return false;
        };
        let Some(typed) = CustomRatio::parse(&entry.text.text) else {
            entry.was_refused = true;
            return false;
        };
        self.stop_typing_a_ratio();
        if let Some(new) = self.pick_typed(typed, &settings.saved_ratios()) {
            settings.save_ratio(new);
        }
        true
    }

    pub(crate) fn remove_saved_ratio(&mut self, settings: &mut CropSettings) -> bool {
        let CropShape::Custom(removed) = self.shape else {
            return false;
        };
        self.forget_the_shape();
        settings.forget_ratio(removed);
        true
    }

    pub(crate) fn follow(&mut self, grip: Grip, drag: &mut Drag, area: Area) -> bool {
        match drag.phase {
            Phase::Down => self.press(grip, area),
            Phase::Move => self.drag([drag.start_x, drag.start_y], [drag.dx, drag.dy], area),
            Phase::Up => return self.release(drag.cancelled()),
        }
        false
    }

    pub(crate) fn press(&mut self, grip: Grip, area: Area) {
        let shown = self.on_stage(area);
        let pivot = [0, 1].map(|axis| shown.frame_origin[axis] + shown.frame_size[axis] / 2.0);
        let frame = match (grip, self.shape.ratio(self.swapped, self.picture)) {
            (Grip::Side(_), Some(ratio)) => shaped(self.frame(), ratio),
            _ => self.frame(),
        };
        let turning_zone_origin = match grip {
            Grip::Turn(side) => shown.origin_of_what_lies_beyond(side),
            Grip::Side(_) | Grip::Move => [0.0, 0.0],
        };
        self.press = Some(Press {
            grip,
            before: self.setting,
            swapped_before: self.swapped,
            draws: grip == Grip::Move && self.draws(),
            frame,
            pivot,
            turning_zone_origin,
        });
    }

    pub(crate) fn drag(&mut self, start: [f32; 2], travel: [f32; 2], area: Area) {
        let Some(press) = self.press else {
            return;
        };
        if travel == [0.0, 0.0] {
            return;
        }
        let points_per_pixel = self.on_stage(area).points_per_pixel;
        let pixels = travel.map(|points| points / points_per_pixel);
        let turn = self.setting.turn;
        match press.grip {
            Grip::Turn(_) => {
                let start = [0, 1].map(|axis| press.turning_zone_origin[axis] + start[axis]);
                let angle_from_pivot = |point: [f32; 2]| {
                    (point[1] - press.pivot[1])
                        .atan2(point[0] - press.pivot[0])
                        .to_degrees()
                };
                let end = [start[0] + travel[0], start[1] + travel[1]];
                let turned = angle_from_pivot(end) - angle_from_pivot(start);
                let turned = (turned + 180.0).rem_euclid(360.0) - 180.0;
                self.straighten(press.before.turn + turned);
            }
            Grip::Move if press.draws => {
                if travel[0].hypot(travel[1]) < DRAWS_FROM_POINTS {
                    self.setting = press.before;
                    self.swapped = press.swapped_before;
                    return;
                }
                let anchor =
                    [0, 1].map(|axis| start[axis] / points_per_pixel - press.frame.half[axis]);
                let pointer = [0, 1].map(|axis| anchor[axis] + pixels[axis]);
                let ratio = self.shape.ratio(press.swapped_before, self.picture);
                self.take_dragged(drawn(anchor, pointer, ratio, self.picture));
            }
            Grip::Move => {
                self.keep_moved(moved(press.frame, self.picture, turn, pixels));
            }
            Grip::Side(side) => {
                let ratio = self.shape.ratio(self.swapped, self.picture);
                self.take_dragged(resized(
                    press.frame,
                    side,
                    pixels,
                    ratio,
                    self.picture,
                    turn,
                ));
            }
        }
    }

    pub(crate) fn release(&mut self, cancelled: bool) -> bool {
        let Some(press) = self.press.take() else {
            return false;
        };
        if cancelled {
            self.setting = press.before;
            self.swapped = press.swapped_before;
        }
        self.swapped != press.swapped_before
    }

    fn take_dragged(&mut self, frame: Frame) {
        if let Some(ratio) = self.shape.ratio(false, self.picture)
            && (ratio - 1.0).abs() > SAME_RATIO_WITHIN
        {
            self.swapped = (ratio > 1.0) != (frame.ratio() > 1.0);
        }
        self.setting.wanted = frame;
        self.setting.base = frame;
        self.setting.touched = true;
    }

    fn keep_moved(&mut self, frame: Frame) {
        self.setting.wanted = frame;
        self.setting.base.center_from_middle = frame.center_from_middle;
        self.setting.touched = true;
    }

    pub(crate) fn on_stage(&self, area: Area) -> OnStage {
        let Picture { width, height } = self.picture;
        let (sin, cos) = self.setting.turn.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        let points_per_pixel = (area.size[0] / (width * cos + height * sin))
            .min(area.size[1] / (width * sin + height * cos))
            .max(f32::EPSILON);
        let middle = [0, 1].map(|axis| area.origin[axis] + area.size[axis] / 2.0);
        let picture_size = [width, height].map(|length| length * points_per_pixel);
        let frame = self.frame();
        let (right, down) = rotated(
            frame.center_from_middle[0],
            frame.center_from_middle[1],
            self.setting.turn,
        );
        let frame_middle =
            [(0, right), (1, down)].map(|(axis, pixels)| middle[axis] + pixels * points_per_pixel);
        let frame_size = frame.half.map(|half| half * 2.0 * points_per_pixel);
        OnStage {
            points_per_pixel,
            picture_origin: [0, 1].map(|axis| middle[axis] - picture_size[axis] / 2.0),
            picture_size,
            frame_origin: [0, 1].map(|axis| frame_middle[axis] - frame_size[axis] / 2.0),
            frame_size,
        }
    }
}

fn in_steps(degrees: f32) -> f32 {
    let limited = degrees.clamp(-MOST_STRAIGHTENING_DEGREES, MOST_STRAIGHTENING_DEGREES);
    // Adding zero turns -0 into 0.
    (limited * ANGLE_STEPS_PER_DEGREE).round() / ANGLE_STEPS_PER_DEGREE + 0.0
}

fn are_the_same(one: Option<Crop>, other: Option<Crop>) -> bool {
    let (Some(one), Some(other)) = (one, other) else {
        return one.is_none() && other.is_none();
    };
    let is_near = |one: f32, other: f32| (one - other).abs() < SAME_EDGE_WITHIN;
    is_near(one.left, other.left)
        && is_near(one.top, other.top)
        && is_near(one.right, other.right)
        && is_near(one.bottom, other.bottom)
        && (one.angle_degrees - other.angle_degrees).abs() < SAME_ANGLE_WITHIN
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANDSCAPE: Picture = Picture {
        width: 6000.0,
        height: 4000.0,
    };
    const AREA: Area = Area {
        origin: [0.0, 0.0],
        size: [600.0, 400.0],
    };
    const TOP_LEFT: Side = Side {
        across: -1,
        down: -1,
    };
    const BOTTOM_RIGHT: Grip = Grip::Side(Side { across: 1, down: 1 });

    fn tool_on(crop: Option<Crop>, last_shape: CropShape) -> CropTool {
        CropTool::new(
            ImageId(0),
            LANDSCAPE,
            Orientation::Normal,
            crop,
            LastShape {
                shape: last_shape,
                swapped: false,
            },
            &[],
        )
    }

    fn drag(tool: &mut CropTool, grip: Grip, start: [f32; 2], travel: [f32; 2]) {
        tool.press(grip, AREA);
        tool.drag(start, travel, AREA);
        tool.release(false);
    }

    #[test]
    fn a_crop_which_was_only_looked_at_is_not_written_again() {
        let lightroom = Crop {
            left: 0.372586,
            top: 0.268112,
            right: 0.835012,
            bottom: 0.782795,
            angle_degrees: -14.7646,
        };
        let mut tool = tool_on(Some(lightroom), CropShape::Square);
        assert_eq!(tool.changed_crop(), None);

        drag(&mut tool, Grip::Move, [0.0, 0.0], [0.0, 0.0]);

        assert_eq!(tool.changed_crop(), None);
        assert_eq!(tool.shape(), CropShape::FiveByFour);
    }

    #[test]
    fn the_shape_used_last_holds_from_the_first_drag_of_a_corner() {
        let mut tool = tool_on(None, CropShape::Square);
        assert_eq!(tool.cut_size(), [6000, 4000]);

        drag(&mut tool, BOTTOM_RIGHT, [600.0, 400.0], [-100.0, -100.0]);

        assert_eq!(tool.cut_size(), [3000, 3000]);
    }

    #[test]
    fn trying_one_shape_after_another_does_not_wear_the_frame_down() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.pick(CropShape::Square);
        tool.pick(CropShape::SixteenByNine);
        tool.swap();
        tool.pick(CropShape::Original);
        tool.swap();

        assert_eq!(tool.cut_size(), [6000, 4000]);
        assert_eq!(tool.changed_crop(), None);
    }

    #[test]
    fn a_swapped_shape_stands_the_other_way() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.pick(CropShape::FiveByFour);
        tool.swap();

        assert_eq!(tool.cut_size(), [3200, 4000]);
    }

    #[test]
    fn a_frame_shrunk_by_turning_grows_back_when_the_angle_returns() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.straighten(5.04);
        assert_eq!(tool.turn(), 5.0);
        assert!(tool.cut_size()[0] < 6000);
        tool.straighten(0.0);

        assert_eq!(tool.cut_size(), [6000, 4000]);
        assert_eq!(tool.changed_crop(), None);
    }

    #[test]
    fn dragging_round_outside_the_frame_turns_the_picture_the_same_way() {
        let mut tool = tool_on(None, CropShape::Original);

        drag(&mut tool, Grip::Turn(TOP_LEFT), [500.0, 200.0], [0.0, 35.0]);

        assert_eq!(tool.turn(), 9.9);
        drag(
            &mut tool,
            Grip::Turn(TOP_LEFT),
            [500.0, 200.0],
            [-200.0, 400.0],
        );
        assert_eq!(tool.turn(), MOST_STRAIGHTENING_DEGREES);
    }

    #[test]
    fn a_cancelled_drag_leaves_the_crop_as_it_was() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.press(BOTTOM_RIGHT, AREA);
        tool.drag([600.0, 400.0], [-300.0, -200.0], AREA);
        tool.release(true);

        assert_eq!(tool.cut_size(), [6000, 4000]);
        assert_eq!(tool.changed_crop(), None);
    }

    fn typed(ratio: &str) -> CustomRatio {
        CustomRatio::parse(ratio).unwrap()
    }

    #[test]
    fn a_typed_ratio_stands_as_typed_and_a_listed_one_is_recognised() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.pick_typed(typed("4:6.4"), &[]);
        assert_eq!(tool.cut_size(), [2500, 4000]);
        assert_eq!(tool.shape().label(), "4:6.4");

        tool.pick_typed(typed("8:10"), &[]);
        assert_eq!((tool.shape(), tool.swapped), (CropShape::FiveByFour, true));
        assert_eq!(tool.cut_size(), [3200, 4000]);
    }

    #[test]
    fn a_ratio_already_in_the_list_is_picked_and_not_added_again() {
        let saved = [typed("7:5")];
        let mut tool = tool_on(None, CropShape::Original);

        assert_eq!(tool.pick_typed(typed("14:10"), &saved), None);
        assert_eq!(tool.cut_size(), [5600, 4000]);
        assert_eq!(tool.pick_typed(typed("5:7"), &saved), None);
        assert_eq!(tool.shape(), CropShape::Custom(typed("7:5")));
        assert!(tool.cut_size()[0] < tool.cut_size()[1]);
        assert_eq!(
            tool.pick_typed(typed("1.91:1"), &saved),
            Some(typed("1.91:1"))
        );
    }

    #[test]
    fn dragging_on_an_uncropped_picture_draws_a_frame_standing_as_drawn() {
        let mut tool = tool_on(None, CropShape::Original);

        drag(&mut tool, Grip::Move, [100.0, 50.0], [2.0, 2.0]);
        assert_eq!(tool.changed_crop(), None);

        drag(&mut tool, Grip::Move, [100.0, 50.0], [150.0, 60.0]);
        assert_eq!(tool.cut_size(), [1500, 1000]);
        assert_eq!(tool.frame().center_from_middle, [-1250.0, -1000.0]);
        assert!(!tool.draws());
        tool.reset();
        drag(&mut tool, Grip::Move, [300.0, 300.0], [-100.0, -240.0]);

        assert_eq!(tool.cut_size(), [1600, 2400]);
        assert!(tool.swapped);
    }

    #[test]
    fn once_cropped_a_drag_inside_moves_the_frame() {
        let mut tool = tool_on(None, CropShape::Original);
        drag(&mut tool, Grip::Move, [100.0, 50.0], [150.0, 100.0]);

        drag(&mut tool, Grip::Move, [10.0, 10.0], [50.0, 0.0]);

        assert_eq!(tool.cut_size(), [1500, 1000]);
        assert_eq!(tool.frame().center_from_middle, [-750.0, -1000.0]);
    }

    #[test]
    fn dragging_a_corner_past_the_diagonal_stands_a_fixed_shape_the_other_way() {
        let mut tool = tool_on(None, CropShape::Original);

        tool.press(BOTTOM_RIGHT, AREA);
        tool.drag([600.0, 400.0], [-450.0, 0.0], AREA);
        assert_eq!(tool.cut_size(), [2667, 4000]);
        assert!(tool.release(false));
        assert!(tool.swapped);

        drag(&mut tool, BOTTOM_RIGHT, [0.0, 0.0], [25.0, -200.0]);
        assert_eq!(tool.cut_size(), [3000, 2000]);
        assert!(!tool.swapped);
    }

    #[test]
    fn a_free_frame_has_no_way_up_to_swap() {
        let mut tool = tool_on(None, CropShape::Free);

        drag(&mut tool, BOTTOM_RIGHT, [600.0, 400.0], [-450.0, 0.0]);

        assert_eq!(tool.cut_size(), [1500, 4000]);
        assert!(!tool.swapped);
    }

    #[test]
    fn an_existing_crop_in_a_saved_ratio_opens_as_that_ratio() {
        let crop = Crop {
            left: 0.0,
            top: 0.25,
            right: 1.0,
            bottom: 0.75,
            angle_degrees: 0.0,
        };

        let tool = CropTool::new(
            ImageId(0),
            LANDSCAPE,
            Orientation::Normal,
            Some(crop),
            LastShape::default(),
            &[typed("3:1")],
        );

        assert_eq!(tool.shape(), CropShape::Custom(typed("3:1")));
    }

    #[test]
    fn a_reset_crop_is_kept_as_a_removal() {
        let crop = Crop {
            left: 0.1,
            top: 0.1,
            right: 0.9,
            bottom: 0.9,
            angle_degrees: 2.0,
        };
        let mut tool = tool_on(Some(crop), CropShape::Original);

        tool.reset();

        assert_eq!(tool.changed_crop(), Some(None));
    }
}
