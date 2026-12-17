use super::Browsing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Grid,
    Single { zoomed: bool },
    Compare { zoomed: bool },
}

impl Browsing {
    pub(crate) fn is_single_view(&self) -> bool {
        matches!(self.view_mode, ViewMode::Single { .. })
    }

    pub(crate) fn is_compare(&self) -> bool {
        matches!(self.view_mode, ViewMode::Compare { .. })
    }

    pub(crate) fn zoomed_level(&self) -> Option<f32> {
        let zoomed = matches!(
            self.view_mode,
            ViewMode::Single { zoomed: true } | ViewMode::Compare { zoomed: true }
        );
        zoomed.then_some(self.zoom.level)
    }
}
