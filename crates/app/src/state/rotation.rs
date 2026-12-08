use std::f32::consts::FRAC_PI_2;

use photorig_core::Orientation;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct QuarterTurns(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Clockwise,
    CounterClockwise,
}

impl QuarterTurns {
    pub(crate) fn swaps_sides(self) -> bool {
        self.0 % 2 == 1
    }

    pub(crate) fn clockwise_quarters(self) -> u8 {
        self.0 % 4
    }

    pub(crate) fn clockwise_radians(self) -> f32 {
        f32::from(self.0) * FRAC_PI_2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MirrorThenTurn {
    mirrored: bool,
    clockwise_quarters: u8,
}

fn as_mirror_then_turn(orientation: Orientation) -> MirrorThenTurn {
    let (mirrored, clockwise_quarters) = match orientation {
        Orientation::Normal => (false, 0),
        Orientation::Rotate90 => (false, 1),
        Orientation::Rotate180 => (false, 2),
        Orientation::Rotate270 => (false, 3),
        Orientation::FlipH => (true, 0),
        Orientation::Transverse => (true, 1),
        Orientation::FlipV => (true, 2),
        Orientation::Transpose => (true, 3),
    };
    MirrorThenTurn {
        mirrored,
        clockwise_quarters,
    }
}

fn from_mirror_then_turn(parts: MirrorThenTurn) -> Orientation {
    match (parts.mirrored, parts.clockwise_quarters % 4) {
        (false, 0) => Orientation::Normal,
        (false, 1) => Orientation::Rotate90,
        (false, 2) => Orientation::Rotate180,
        (false, _) => Orientation::Rotate270,
        (true, 0) => Orientation::FlipH,
        (true, 1) => Orientation::Transverse,
        (true, 2) => Orientation::FlipV,
        (true, _) => Orientation::Transpose,
    }
}

pub(crate) fn turned(orientation: Orientation, turn: Turn) -> Orientation {
    let parts = as_mirror_then_turn(orientation);
    let quarters = match turn {
        Turn::Clockwise => 1,
        Turn::CounterClockwise => 3,
    };
    from_mirror_then_turn(MirrorThenTurn {
        clockwise_quarters: parts.clockwise_quarters + quarters,
        ..parts
    })
}

pub(crate) fn turns_from(stored: Orientation, wanted: Orientation) -> Option<QuarterTurns> {
    let (stored, wanted) = (as_mirror_then_turn(stored), as_mirror_then_turn(wanted));
    (stored.mirrored == wanted.mirrored)
        .then(|| QuarterTurns((wanted.clockwise_quarters + 4 - stored.clockwise_quarters) % 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_ORIENTATION: [Orientation; 8] = [
        Orientation::Normal,
        Orientation::FlipH,
        Orientation::Rotate180,
        Orientation::FlipV,
        Orientation::Transpose,
        Orientation::Rotate90,
        Orientation::Transverse,
        Orientation::Rotate270,
    ];

    #[test]
    fn four_turns_either_way_come_back_and_opposite_turns_cancel() {
        for orientation in EVERY_ORIENTATION {
            let clockwise = turned(orientation, Turn::Clockwise);
            assert_eq!(turned(clockwise, Turn::CounterClockwise), orientation);
            let around = (0..4).fold(orientation, |current, _| turned(current, Turn::Clockwise));
            assert_eq!(around, orientation);
        }
    }

    #[test]
    fn turning_a_camera_portrait_clockwise_lands_on_the_next_exif_value() {
        assert_eq!(
            turned(Orientation::Rotate90, Turn::Clockwise),
            Orientation::Rotate180
        );
        assert_eq!(
            turned(Orientation::Normal, Turn::CounterClockwise),
            Orientation::Rotate270
        );
        assert_eq!(
            turned(Orientation::FlipH, Turn::Clockwise),
            Orientation::Transverse
        );
    }

    #[test]
    fn the_turns_between_two_orientations_exist_only_without_a_flip_between_them() {
        let half_a_turn = turns_from(Orientation::Rotate90, Orientation::Rotate270).unwrap();
        let a_quarter = turns_from(Orientation::Rotate90, Orientation::Rotate180).unwrap();

        assert!(!half_a_turn.swaps_sides());
        assert!(a_quarter.swaps_sides());
        assert_eq!(turns_from(Orientation::Normal, Orientation::FlipH), None);
    }
}
