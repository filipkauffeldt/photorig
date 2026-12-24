use rune::WindowPlacement;

use crate::panels::Panels;
use crate::theme::size;

const SIDE_PANELS_WIDTH: f32 = size::SIDEBAR + size::INSPECTOR + 2.0 * size::INSET;
const INITIAL_STAGE_HEIGHT: f32 = 600.0;
const INITIAL_WINDOW_HEIGHT: f32 = 0.0;

pub(crate) struct WindowLayout {
    stage_size: [f32; 2],
    header_width: f32,
    window_size: [f32; 2],
    full_screen: bool,
    display_scale: f32,
    pub(crate) panels: Panels,
    pub(crate) app_title: String,
}

impl WindowLayout {
    pub(super) fn new(window_width: f32) -> Self {
        Self {
            stage_size: [width_beside_the_panels(window_width), INITIAL_STAGE_HEIGHT],
            header_width: window_width - size::SIDEBAR - size::INSET,
            window_size: [window_width, INITIAL_WINDOW_HEIGHT],
            full_screen: false,
            display_scale: 1.0,
            panels: Panels::default(),
            app_title: String::new(),
        }
    }

    pub(crate) fn stage_size(&self) -> [f32; 2] {
        self.stage_size
    }

    pub(crate) fn header_width(&self) -> f32 {
        self.header_width
    }

    pub(crate) fn window_size(&self) -> [f32; 2] {
        self.window_size
    }

    pub(crate) fn full_screen(&self) -> bool {
        self.full_screen
    }

    pub(crate) fn display_scale(&self) -> f32 {
        self.display_scale
    }

    pub(crate) fn resize_window(&mut self, width: f32, height: f32, display_scale: f32) {
        self.window_size = [width, height];
        self.display_scale = display_scale;
    }

    pub(crate) fn resize_stage(&mut self, width: f32, height: f32) {
        self.stage_size = [width, height];
    }

    pub(crate) fn resize_header(&mut self, width: f32) {
        self.header_width = width;
    }

    pub(crate) fn note_window_placement(&mut self, placement: WindowPlacement) {
        self.full_screen = placement.full_screen;
    }

    pub(crate) fn set_full_screen(&mut self, full_screen: bool) {
        self.full_screen = full_screen;
    }
}

pub(super) fn width_beside_the_panels(window_width: f32) -> f32 {
    window_width - SIDE_PANELS_WIDTH
}
