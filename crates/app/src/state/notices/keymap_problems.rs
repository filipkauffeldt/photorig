use super::Notices;

impl Notices {
    pub(crate) fn keymap_problems(&self) -> &[String] {
        &self.keymap_problems
    }

    pub(in crate::state) fn replace_keymap_problems(&mut self, problems: Vec<String>) {
        self.keymap_problems = problems;
    }

    pub(in crate::state) fn has_keymap_problems(&self) -> bool {
        !self.keymap_problems.is_empty()
    }

    pub(in crate::state) fn clear_keymap_problems(&mut self) {
        self.keymap_problems.clear();
    }
}
