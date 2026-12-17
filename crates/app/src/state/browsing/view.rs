use super::Browsing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Grid,
    Single { zoomed: bool },
    Compare { zoomed: bool },
}

impl Browsing {
    pub(crate) fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    pub(crate) fn is_single_view(&self) -> bool {
        matches!(self.view_mode, ViewMode::Single { .. })
    }

    pub(crate) fn is_compare(&self) -> bool {
        matches!(self.view_mode, ViewMode::Compare { .. })
    }

    pub(in crate::state) fn show_grid(&mut self) {
        self.view_mode = ViewMode::Grid;
    }

    pub(in crate::state) fn show_single_view(&mut self) {
        self.view_mode = ViewMode::Single { zoomed: false };
    }
}
