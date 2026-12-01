use std::f32::consts::FRAC_PI_2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct QuarterTurns(u8);

impl QuarterTurns {
    pub(crate) fn turned_clockwise(self) -> Self {
        Self((self.0 + 1) % 4)
    }

    pub(crate) fn turned_counter_clockwise(self) -> Self {
        Self((self.0 + 3) % 4)
    }

    pub(crate) fn swaps_sides(self) -> bool {
        self.0 % 2 == 1
    }

    pub(crate) fn clockwise_radians(self) -> f32 {
        f32::from(self.0) * FRAC_PI_2
    }
}
