use std::ops::Range;

use photorig_meta::{
    CodeReplacementSet, ExpansionContext, expand_codes_then_variables, instant_replacement,
};
use rune::{Key, KeyEvent, TextEdit};

use super::expansion::{caret_after_passes, changed_range, remove_spans, typed_spans};

const UNDO_STEPS_BEHIND_A_REMOVAL: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Replaced,
    Removed,
}

pub(crate) struct ReplacedCode {
    pub(crate) code: String,
    pub(crate) replacement: String,
}

struct CodeReplacement {
    instantly: Option<ReplacedCode>,
    replaced_text: String,
    removed_text: String,
    caret_when_removed: usize,
    caret_when_replaced: usize,
    phase: Phase,
}

#[derive(Default)]
pub(crate) struct FieldEditor {
    pub(crate) text: TextEdit,
    last_key_types: bool,
    replacement: Option<CodeReplacement>,
}

impl FieldEditor {
    pub(crate) fn show(&mut self, content: &str) {
        self.text.replace_text(content);
        self.replacement = None;
    }

    pub(crate) fn show_if_different(&mut self, content: &str) {
        if self.text.text != content {
            self.show(content);
        }
    }

    pub(crate) fn note_key(&mut self, event: &KeyEvent) {
        self.last_key_types = types_or_deletes(event);
    }

    pub(crate) fn replace_typed_code(&mut self, codes: &CodeReplacementSet) {
        let typed = std::mem::take(&mut self.last_key_types);
        if !typed || self.text.is_composing() || self.text.anchor != self.text.focus {
            return;
        }
        let caret = self.text.focus;
        let Some(instant) = instant_replacement(&self.text.text, caret, codes) else {
            return;
        };
        let typed_text = self.text.text.clone();
        let code = instant.start..instant.end;
        self.replace_range(code.clone(), &instant.replacement);
        self.remember_replacement(&typed_text, std::slice::from_ref(&code), caret);
        if let Some(remembered) = &mut self.replacement {
            remembered.instantly = Some(ReplacedCode {
                code: typed_text[code].to_owned(),
                replacement: instant.replacement,
            });
        }
    }

    pub(crate) fn just_replaced_code(&self) -> Option<&ReplacedCode> {
        let remembered = self.replacement.as_ref()?;
        let still_showing =
            remembered.phase == Phase::Replaced && remembered.replaced_text == self.text.text;
        remembered.instantly.as_ref().filter(|_| still_showing)
    }

    pub(crate) fn forget_replacement(&mut self) {
        self.replacement = None;
    }

    pub(crate) fn expand_all(
        &mut self,
        codes: &CodeReplacementSet,
        context: &ExpansionContext,
    ) -> Vec<String> {
        let typed_text = self.text.text.clone();
        let outcome = expand_codes_then_variables(&typed_text, context, Some(codes));
        if outcome.text != typed_text {
            let caret = self.text.focus;
            let change = changed_range(&typed_text, &outcome.text);
            self.replace_range(change.replaced, &change.text);
            let passes = [&outcome.code_edits[..], &outcome.variable_edits[..]];
            self.text.set_caret(caret_after_passes(caret, &passes));
            self.remember_replacement(&typed_text, &typed_spans(&passes), caret);
        }
        outcome.unresolved
    }

    pub(crate) fn undo_replacement(&mut self) -> bool {
        let Some(replacement) = &mut self.replacement else {
            return false;
        };
        match replacement.phase {
            Phase::Replaced if self.text.text == replacement.replaced_text => {
                replacement.phase = Phase::Removed;
                let removed = replacement.removed_text.clone();
                let caret = replacement.caret_when_removed;
                let change = changed_range(&self.text.text, &removed);
                self.replace_range(change.replaced, &change.text);
                self.text.set_caret(caret);
                true
            }
            Phase::Removed if self.text.text == replacement.removed_text => {
                self.replacement = None;
                for _ in 0..UNDO_STEPS_BEHIND_A_REMOVAL {
                    self.text.undo();
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn redo_replacement(&mut self) -> bool {
        let Some(replacement) = &mut self.replacement else {
            return false;
        };
        match replacement.phase {
            // Redoing now would re-apply the removal that was just taken back.
            Phase::Replaced => self.text.text == replacement.replaced_text,
            Phase::Removed if self.text.text == replacement.removed_text => {
                replacement.phase = Phase::Replaced;
                let caret = replacement.caret_when_replaced;
                self.text.undo();
                self.text.set_caret(caret);
                true
            }
            Phase::Removed => false,
        }
    }

    fn replace_range(&mut self, range: Range<usize>, replacement: &str) {
        self.text.undo_group(|edit| {
            edit.set_selection(range.start, range.end);
            edit.insert(replacement);
        });
    }

    fn remember_replacement(
        &mut self,
        typed_text: &str,
        spans: &[Range<usize>],
        typed_caret: usize,
    ) {
        let removal = remove_spans(typed_text, spans);
        if spans.is_empty() || removal.text == self.text.text {
            return;
        }
        self.replacement = Some(CodeReplacement {
            instantly: None,
            replaced_text: self.text.text.clone(),
            caret_when_removed: removal.caret_at(typed_caret),
            removed_text: removal.text,
            caret_when_replaced: self.text.focus,
            phase: Phase::Replaced,
        });
    }
}

// Pastes, undo and input method commits arrive without such a key, so they never replace.
fn types_or_deletes(event: &KeyEvent) -> bool {
    match &event.key {
        Key::Text(text) => text.chars().count() == 1 && !event.is_command_chord(),
        Key::Backspace | Key::Delete => true,
        _ => false,
    }
}
