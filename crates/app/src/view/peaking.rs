use rune::{El, Pixels};

use super::picture::turned_picture;
use crate::state::QuarterTurns;

pub(super) fn peaking_overlay(
    marks: Option<Pixels>,
    index: usize,
    turns: QuarterTurns,
    width: f32,
    height: f32,
) -> Option<El> {
    marks.map(|marks| turned_picture(&marks, turns, width, height).key(format!("peaking{index}")))
}
