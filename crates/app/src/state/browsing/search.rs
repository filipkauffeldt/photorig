use rune::TextEdit;

pub(crate) struct Search {
    pub(crate) open: bool,
    pub(crate) edit: TextEdit,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            open: false,
            edit: TextEdit::new(""),
        }
    }
}
