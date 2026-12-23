use std::ops::Range;
use std::rc::Rc;

use photorig_meta::token_ranges;
use rune::{El, FieldMenuContext, PopupEntry, PopupMenu, Tx};

use crate::metadata::{CodeTables, Field};
use crate::settings::General;
use crate::state::State;

const RUNE_LEARN_ITEM: &str = "learn-spelling";
const ADD_WORD_ITEM: &str = "add-word:";

#[derive(Clone, Copy)]
pub(crate) struct SpellCheck<'state> {
    pub(crate) on: bool,
    pub(crate) codes: &'state CodeTables,
}

impl SpellCheck<'_> {
    pub(crate) fn apply(self, field: Field, text: &str, built: El) -> El {
        if !is_prose(field) {
            return built;
        }
        let on = self.on;
        let ours = if on {
            self.not_to_be_marked(text)
        } else {
            Vec::new()
        };
        let text: Rc<str> = text.into();
        configure_the_editor(built, &|editor| configure(editor, on, &ours, text.clone()))
            .on_spellcheck(on, |state: &mut State, on, _: &mut Tx| {
                state.set_check_spelling(on);
            })
            .on_spellcheck_languages(|state: &mut State, languages, _: &mut Tx| {
                state.keep_spelling_languages(languages);
            })
    }

    fn not_to_be_marked(self, text: &str) -> Vec<Range<usize>> {
        let mut ranges = token_ranges(text, self.codes.set());
        ranges.extend(self.codes.known_words().ranges_in(text));
        ranges
    }
}

fn is_prose(field: Field) -> bool {
    matches!(
        field,
        Field::Description
            | Field::Headline
            | Field::Title
            | Field::Instructions
            | Field::AltText
            | Field::ExtendedDescription
    )
}

// why: the kit's fields offer no skip ranges, so they go to the editor nested inside the built field.
fn configure_the_editor(mut element: El, configure: &dyn Fn(El) -> El) -> El {
    element.children = std::mem::take(&mut element.children)
        .into_iter()
        .map(|child| configure_the_editor(child, configure))
        .collect();
    configure(element)
}

fn configure(element: El, on: bool, skipped: &[Range<usize>], text: Rc<str>) -> El {
    element
        .spellcheck(on)
        .spellcheck_skip(skipped.iter().cloned())
        .field_menu(
            move |_: &mut State, context: &FieldMenuContext, menu| {
                with_our_learn_item(menu, context, &text)
            },
            |state: &mut State, item: &str, _: &FieldMenuContext, _: &mut Tx| {
                if let Some(word) = item.strip_prefix(ADD_WORD_ITEM) {
                    state.add_spelling_word(word);
                }
            },
        )
}

// why: Rune learns a word without telling the app, and Linux forgets it at exit.
fn with_our_learn_item(mut menu: PopupMenu, context: &FieldMenuContext, text: &str) -> PopupMenu {
    let Some(word) = context
        .misspelled_word()
        .and_then(|(start, end)| text.get(start..end))
    else {
        return menu;
    };
    for entry in &mut menu.entries {
        if let PopupEntry::Item(item) = entry
            && item.id == RUNE_LEARN_ITEM
        {
            item.id = format!("{ADD_WORD_ITEM}{word}");
        }
    }
    menu
}

pub(crate) fn hand_to_the_checker(general: &General) {
    rune::spell::set_languages(&general.spelling_languages);
    // why: Windows and macOS keep learned words themselves; Linux holds them until exit.
    if cfg!(target_os = "linux") {
        for word in &general.added_words {
            rune::spell::learn(word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_free_text_fields_are_prose() {
        let checked: Vec<Field> = Field::ALL
            .into_iter()
            .filter(|&field| is_prose(field))
            .collect();

        assert_eq!(
            checked,
            [
                Field::Headline,
                Field::Description,
                Field::Title,
                Field::Instructions,
                Field::AltText,
                Field::ExtendedDescription,
            ]
        );
    }
}
