use super::Overlay;

#[derive(Default)]
pub(crate) struct OverlayStack {
    pub(crate) top: Overlay,
    pub(super) beneath: Vec<Overlay>,
}

impl OverlayStack {
    pub(crate) fn open_over(&mut self, dialog: Overlay) {
        let opened_over = std::mem::replace(&mut self.top, dialog);
        if !matches!(opened_over, Overlay::None) {
            self.beneath.push(opened_over);
        }
    }

    pub(super) fn close_the_top(&mut self) -> Overlay {
        let uncovered = self.beneath.pop().unwrap_or(Overlay::None);
        std::mem::replace(&mut self.top, uncovered)
    }

    pub(super) fn close_all(&mut self) -> Vec<Overlay> {
        let top = std::mem::take(&mut self.top);
        let mut closed = std::mem::take(&mut self.beneath);
        closed.push(top);
        closed
    }
}
