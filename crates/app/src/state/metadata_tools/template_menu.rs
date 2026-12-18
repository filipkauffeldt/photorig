use rune::PointerPress;

use super::MetadataTools;

impl MetadataTools {
    pub(crate) fn open_template_menu(&mut self, press: PointerPress) {
        self.template_menu = Some((press.x, press.y));
    }

    pub(crate) fn close_template_menu(&mut self) {
        self.template_menu = None;
    }
}
