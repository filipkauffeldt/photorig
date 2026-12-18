use rune::PointerPress;

use super::MetadataTools;

impl MetadataTools {
    pub(crate) fn template_menu(&self) -> Option<(f32, f32)> {
        self.template_menu
    }

    pub(crate) fn open_template_menu(&mut self, press: PointerPress) {
        self.template_menu = Some((press.x, press.y));
    }

    pub(crate) fn close_template_menu(&mut self) {
        self.template_menu = None;
    }
}
