use rune::{Tx, WheelEvent};

use super::{State, ViewMode};
use cull_core::Action;

const POINTS_PER_PHOTO: f32 = 90.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    Backward,
}

#[derive(Debug, Default)]
pub(crate) struct WheelTravel {
    accumulated: f32,
}

impl WheelTravel {
    pub(crate) fn step(&mut self, wheel: &WheelEvent) -> Option<Direction> {
        if wheel.momentum {
            return None;
        }
        let travel = dominant_travel(wheel);
        if travel == 0.0 {
            return None;
        }
        if wheel.notch {
            self.accumulated = 0.0;
            return Some(direction_of(travel));
        }
        if travel.signum() != self.accumulated.signum() {
            self.accumulated = 0.0;
        }
        self.accumulated += travel;
        let crossed = self.accumulated.abs() >= POINTS_PER_PHOTO;
        crossed.then(|| {
            self.accumulated = 0.0;
            direction_of(travel)
        })
    }
}

fn dominant_travel(wheel: &WheelEvent) -> f32 {
    match wheel.dy.abs() >= wheel.dx.abs() {
        true => wheel.dy,
        false => wheel.dx,
    }
}

fn direction_of(travel: f32) -> Direction {
    match travel < 0.0 {
        true => Direction::Forward,
        false => Direction::Backward,
    }
}

impl State {
    pub(crate) fn wheel_through_photos_at_fit(
        &mut self,
        wheel: WheelEvent,
        transaction: &mut Tx,
    ) -> bool {
        match self.view_mode {
            ViewMode::Single { zoomed: false } => self.wheel_through_photos(wheel, transaction),
            _ => false,
        }
    }

    pub(crate) fn wheel_through_photos(&mut self, wheel: WheelEvent, transaction: &mut Tx) -> bool {
        if !self.is_single_view() {
            return false;
        }
        if let Some(direction) = self.wheel_travel.step(&wheel) {
            let action = match direction {
                Direction::Forward => Action::NextImage,
                Direction::Backward => Action::PrevImage,
            };
            if let Some(target) = self.navigation_target(action) {
                self.move_cursor(target, transaction);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(dx: f32, dy: f32) -> WheelEvent {
        WheelEvent::new(dx, dy)
    }

    fn notch(dy: f32) -> WheelEvent {
        wheel(0.0, dy).notch(true)
    }

    #[test]
    fn every_notch_moves_one_photo_whatever_its_size() {
        let mut travel = WheelTravel::default();

        assert_eq!(travel.step(&notch(-120.0)), Some(Direction::Forward));
        assert_eq!(travel.step(&notch(-5.0)), Some(Direction::Forward));
        assert_eq!(travel.step(&notch(40.0)), Some(Direction::Backward));
    }

    #[test]
    fn trackpad_deltas_add_up_to_a_photo_and_a_flick_moves_one_step_at_a_time() {
        let mut travel = WheelTravel::default();

        assert_eq!(travel.step(&wheel(0.0, -30.0)), None);
        assert_eq!(travel.step(&wheel(0.0, -30.0)), None);
        assert_eq!(travel.step(&wheel(0.0, -40.0)), Some(Direction::Forward));
        assert_eq!(travel.step(&wheel(0.0, -2000.0)), Some(Direction::Forward));
        assert_eq!(travel.step(&wheel(0.0, -10.0)), None);
    }

    #[test]
    fn turning_back_forgets_what_was_gathered_the_other_way() {
        let mut travel = WheelTravel::default();
        travel.step(&wheel(0.0, -80.0));

        assert_eq!(travel.step(&wheel(0.0, 30.0)), None);
        assert_eq!(travel.step(&wheel(0.0, 70.0)), Some(Direction::Backward));
    }

    #[test]
    fn right_goes_forward_and_left_goes_back_and_coasting_is_ignored() {
        let mut travel = WheelTravel::default();

        assert_eq!(
            travel.step(&wheel(-50.0, 0.0).notch(true)),
            Some(Direction::Forward)
        );
        assert_eq!(
            travel.step(&wheel(50.0, 0.0).notch(true)),
            Some(Direction::Backward)
        );
        let coasting = wheel(0.0, -500.0).momentum(true);
        assert_eq!(travel.step(&coasting), None);
    }
}
