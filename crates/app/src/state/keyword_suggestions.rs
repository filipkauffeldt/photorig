use std::collections::HashMap;

use super::{Overlay, State};
use crate::metadata::{Field, add_keyword, count_keywords, suggest_keywords};

#[derive(Default)]
pub(crate) struct KeywordSuggestions {
    shown: Vec<String>,
    chosen: Option<usize>,
}

impl KeywordSuggestions {
    pub(crate) fn shown(&self) -> &[String] {
        &self.shown
    }

    pub(crate) fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    pub(super) fn clear(&mut self) {
        self.shown.clear();
        self.chosen = None;
    }

    fn fill(&mut self, shown: Vec<String>) {
        self.shown = shown;
        self.chosen = None;
    }

    fn chosen_keyword(&self) -> Option<String> {
        self.chosen
            .and_then(|position| self.shown.get(position).cloned())
    }

    fn move_chosen(&mut self, forward: bool) -> bool {
        if self.shown.is_empty() {
            return false;
        }
        let count = self.shown.len();
        self.chosen = match (forward, self.chosen) {
            (true, None) => Some(0),
            (true, Some(position)) => Some((position + 1) % count),
            (false, None) => Some(count - 1),
            (false, Some(position)) => Some((position + count - 1) % count),
        };
        true
    }
}

#[derive(Default)]
pub(super) struct KeywordCounts {
    key: Option<(u64, u64)>,
    counts: HashMap<String, u32>,
}

impl State {
    pub(crate) fn keyword_suggestions(&self) -> Option<&KeywordSuggestions> {
        let hidden = !matches!(self.overlay.top, Overlay::None)
            || self.menus.has_an_open_menu()
            || self.metadata_tools.template_menu().is_some()
            || !self.settings.panels.metadata
            || self.browsing.has_several_selected()
            || !self.inspector.editor(Field::Keywords).text.focused;
        (!hidden).then_some(&self.inspector.keywords)
    }

    pub(super) fn refresh_keyword_suggestions(&mut self) {
        let key = (
            self.metadata.fields_version(),
            self.browsing.order().version(),
        );
        if self.inspector.keyword_counts.key != Some(key) {
            let mut counts = HashMap::new();
            for (index, record) in self.photos.records().iter().enumerate() {
                if self.photos.placeholders().is_withdrawn(index) {
                    continue;
                }
                if let Some(fields) = self.metadata.searchable_fields(record.id) {
                    count_keywords(&mut counts, &fields.keywords);
                }
            }
            self.inspector.keyword_counts = KeywordCounts {
                key: Some(key),
                counts,
            };
        }
        let shown = match self.current_photo() {
            Some(photo) => {
                let own = self
                    .metadata
                    .searchable_fields(photo)
                    .map_or(&[][..], |fields| fields.keywords.as_slice());
                let typed = self.inspector.editor(Field::Keywords).text.text.as_str();
                let delimiter = self.metadata_tools.codes().set().delimiter();
                suggest_keywords(typed, own, &self.inspector.keyword_counts.counts, delimiter)
            }
            None => Vec::new(),
        };
        self.inspector.keywords.fill(shown);
    }

    pub(super) fn dismiss_keyword_suggestions(&mut self) -> bool {
        if self
            .keyword_suggestions()
            .is_none_or(|suggestions| suggestions.shown().is_empty())
        {
            return false;
        }
        self.inspector.keywords.clear();
        true
    }

    pub(super) fn move_keyword_suggestion(&mut self, forward: bool) -> bool {
        if self.keyword_suggestions().is_none() {
            return false;
        }
        self.inspector.keywords.move_chosen(forward)
    }

    pub(super) fn add_chosen_or_typed_keyword(&mut self) {
        let chosen = self
            .keyword_suggestions()
            .and_then(KeywordSuggestions::chosen_keyword);
        match chosen {
            Some(keyword) => self.add_chosen_keyword(keyword),
            None => self.add_typed_keyword(),
        }
    }

    pub(crate) fn add_chosen_keyword(&mut self, keyword: String) {
        self.change_keywords(|keywords| add_keyword(keywords, &keyword));
        self.inspector.editor_mut(Field::Keywords).show("");
        self.inspector.keywords.clear();
    }
}
