use super::Browsing;

impl Browsing {
    pub(crate) fn stage_cursor(&mut self, index: usize) {
        self.cursor = index;
    }

    pub(crate) fn stage_grid_width(&mut self, width: f32) {
        self.resize_grid(width, self.grid.height(), self.grid.display_scale());
    }

    pub(crate) fn stage_grid_height(&mut self, height: f32) {
        self.resize_grid(self.grid.width(), height, self.grid.display_scale());
    }
}
