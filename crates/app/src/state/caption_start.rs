use rune::TextEdit;

use super::State;
use crate::metadata::{CaptionPreview, CaptionStartRules, RuleKind};

const SAMPLE_CAPTION: &str = "20261201 Supporters arrive at the ground";

pub(super) fn caption_start_inputs(rules: &CaptionStartRules) -> Vec<TextEdit> {
    rules
        .in_order()
        .iter()
        .map(|rule| TextEdit::new(rule.value()))
        .collect()
}

impl State {
    pub(crate) fn add_caption_start_rule(&mut self) {
        self.settings.caption_start.add_blank_rule();
        let mut input = TextEdit::new("");
        input.focused = true;
        if let Some(window) = self.overlay.settings_window_mut() {
            window.caption_start_inputs.push(input);
        }
        self.save_settings();
    }

    pub(crate) fn remove_caption_start_rule(&mut self, position: usize) {
        self.settings.caption_start.remove(position);
        let inputs = caption_start_inputs(&self.settings.caption_start);
        if let Some(window) = self.overlay.settings_window_mut() {
            window.caption_start_inputs = inputs;
        }
        self.save_settings();
    }

    pub(crate) fn choose_caption_start_kind(&mut self, position: usize, kind: RuleKind) {
        self.settings.caption_start.change_kind(position, kind);
        self.save_settings();
    }

    pub(crate) fn adopt_typed_caption_start_value(&mut self, position: usize) {
        let typed = self
            .overlay
            .settings_window()
            .and_then(|window| window.caption_start_inputs.get(position));
        let Some(typed) = typed.map(|input| input.text.clone()) else {
            return;
        };
        self.settings.caption_start.change_value(position, &typed);
        self.save_settings();
    }

    pub(crate) fn caption_start_preview(&self) -> Option<CaptionPreview> {
        let rules = &self.settings.caption_start;
        let caption = self.selected_caption().unwrap_or(SAMPLE_CAPTION);
        (!rules.in_order().is_empty()).then(|| rules.preview_of(caption))
    }

    fn selected_caption(&self) -> Option<&str> {
        self.browsing.focused_index()?;
        let caption = self.current_fields()?.description.as_deref()?;
        (!caption.trim().is_empty()).then_some(caption)
    }
}
