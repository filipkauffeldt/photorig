use crate::theme::size;

const SIDE_PANELS_WIDTH: f32 = size::SIDEBAR + size::INSPECTOR + 2.0 * size::INSET;
const INITIAL_STAGE_HEIGHT: f32 = 600.0;
const INITIAL_WINDOW_HEIGHT: f32 = 0.0;

pub(crate) struct WindowLayout {
    pub(crate) stage_size: [f32; 2],
    pub(crate) header_width: f32,
    pub(crate) window_size: [f32; 2],
    pub(crate) full_screen: bool,
    pub(crate) display_scale: f32,
}

impl WindowLayout {
    pub(super) fn new(window_width: f32) -> Self {
        Self {
            stage_size: [width_beside_the_panels(window_width), INITIAL_STAGE_HEIGHT],
            header_width: window_width - size::SIDEBAR - size::INSET,
            window_size: [window_width, INITIAL_WINDOW_HEIGHT],
            full_screen: false,
            display_scale: 1.0,
        }
    }
}

pub(super) fn width_beside_the_panels(window_width: f32) -> f32 {
    window_width - SIDE_PANELS_WIDTH
}
